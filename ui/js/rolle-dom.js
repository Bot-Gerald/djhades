import {
  setzen, entfernen, notenWerte, velocitySetzen,
  imRahmen, alsClips, notenName, schwarzeTaste,
} from './piano-roll.js';
import { leeren, klick, marquee, beschneiden } from './schnitt-auswahl.js';
import { ziehe } from './ziehen.js';
import { notenAusRolle, schritteZeit } from './piano-roll-quelle.js';
import { zeitEinheiten, zeitBeats } from './schnitt-ebenen-modell.js';
import { seqSperrHinweis } from './seq-sperrhinweis.js';
import { seqSichtfenster, seqNoteImFenster, seqVelocityImFenster, seqLinealImFenster } from './seq-sichtfenster.js';
import { seqStartpunktRasten, seqStartpunktText } from './seq-startpunkt.js';
import { symbol } from './symbole.js';

// 20 px je Halbton statt 28.
const ZEILE = 20, TASTE = 72, LINEAL = 24, HALBTOENE = 128;
/** Für Proben: die Maße, mit denen Zeiger in Tonhöhe und Zeit umgerechnet werden. */
export const SEQ_NOTEN_GEOMETRIE = Object.freeze({ZEILE, TASTE, LINEAL});
const begrenze = (n, a, b) => Math.max(a, Math.min(b, n));
const gleich = (a, b) => JSON.stringify(a.noten) === JSON.stringify(b.noten);

/**
 * Die DOM-Rolle des Studios, ein Knopf je Note: der Rückfall, wo keine Leinwand zur Verfügung steht (die
 * Modellproben in Node). Im Browser zeichnet `ruesteSeqNotenraster` die Rolle auf dem Kern.
 *
 * Freie Noten auf dem gemeinsamen kanonischen Muster.
 */
export function ruesteDomRolle(host, {aendern, verlauf, vorhoeren = () => {}, schreibstatus, auftragsphase, mitlaufen = () => true, startpunktSetzen = () => {}}) {
  const el = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className:klasse, textContent:text});
  const band = el('div', 'seq-notenband');
  const werkzeuge = el('div','seq-notenwerkzeuge');
  werkzeuge.setAttribute('role','group'); werkzeuge.setAttribute('aria-label','Notenwerkzeug');
  const knopf = (name, tat, gruppe = band) => {
    const k = el('button', 'knopf knopf-still knopf-schmal', name);
    k.type = 'button'; k.addEventListener('click', tat); gruppe.append(k); return k;
  };
  // Dieselbe Leiste wie die Leinwandrolle: Symbolknöpfe ohne Wort, Name in `aria-label` und `title`,
  // Werkzeugtasten W, E, R. Ohne SVG-Dokument (Node) bleibt der Knopf ohne Bild, Name und Taste gelten trotzdem.
  const symbolKnopf=(sym,name,tat,gruppe=band,taste='')=>{
    const k=knopf('',tat,gruppe);k.classList?.add('seq-rollensymbol');k.dataset.nurSymbol='true';
    try{k.append(symbol(sym,18));}catch{/* kein SVG-Dokument */}
    if(taste){k.append(el('kbd','seq-tastenmarke',taste));k.setAttribute('aria-keyshortcuts',taste);}
    k.setAttribute('aria-label',name);k.title=taste?`${name} (${taste})`:name;
    return k;
  };
  const werkzeugKnoepfe = new Map();
  for (const [id,sym,name,taste] of [['zeichnen','stift','Zeichnen','W'],['auswaehlen','zeiger','Auswählen','E'],['loeschen','radierer','Radieren','R']]) {
    const k=symbolKnopf(sym,name,()=>{if(!geste){werkzeug=id;zeichne();}},werkzeuge,taste);
    k.dataset.werkzeug=id;
    werkzeugKnoepfe.set(id,k);
  }
  const rasterLabel=el('label','seq-notenrasterwahl');rasterLabel.title='Raster';
  try{rasterLabel.append(symbol('magnet',18));}catch{/* kein SVG-Dokument */}
  const rasterWahl=el('select',''); rasterWahl.setAttribute('aria-label','Zeitraster der Piano Roll');
  for (const teil of [4,8,16,32]) {const o=el('option','',`1/${teil}`);o.value=String(16/teil);rasterWahl.append(o);}
  rasterWahl.value='1';
  rasterWahl.addEventListener('change',()=>{
    const wert=Number(rasterWahl.value);
    if(!geste&&[4,2,1,.5].includes(wert)){rasterSchritt=wert;dauer=wert;masse();zeichne();}
  });
  rasterLabel.append(rasterWahl); band.append(werkzeuge,rasterLabel);
  // Noten der anderen Kanäle: per Vorgabe aus. Eingeschaltet sind sie eine
  // gestrichelte Kontur mit der Kanalnummer und fangen keinen Klick.
  let geister=false;
  const geisterLabel=el('label','seq-notengeister schalter');geisterLabel.title='Noten der anderen Kanäle als Kontur zeigen';
  const geisterFeld=el('input','');geisterFeld.type='checkbox';
  geisterFeld.setAttribute('aria-label','Noten der anderen Kanäle als Kontur einblenden');
  geisterFeld.addEventListener('change',()=>{geister=geisterFeld.checked;zeichne();});
  geisterLabel.append(geisterFeld);
  try{geisterLabel.append(symbol('ansicht',16));}catch{/* kein SVG-Dokument */}
  geisterLabel.append(el('span','','Andere'));
  // Rückgängig und Wiederholen stehen im Kopf des Studios und auf Strg+Z/Y; kein zweites Paar in der Rolle.
  const aktionen=el('div','seq-notenaktionen');band.append(aktionen);
  const kopieren = knopf('Kopieren',()=>kopiere(),aktionen);
  const einfuegen = knopf('Einfügen',()=>einfuegenBei(einsetzSchritt),aktionen);
  const duplizieren = knopf('Duplizieren',()=>dupliziere(),aktionen);
  const loeschen = knopf('Entfernen', () => { if (rolle) void schreibe(entfernen(rolle, auswahl.ids)); },aktionen);
  loeschen.disabled = true;
  const zoomOut = symbolKnopf('minus','Notenraster verkleinern', () => zoom(-1));
  const zoomIn = symbolKnopf('plus','Notenraster vergrößern', () => zoom(1));
  const fit = symbolKnopf('stueck','Ganzes Muster und eigene Töne einpassen', () => {
    if (!rolle || geste) return;
    eingepasst = true; fitBreite = 0; zentrieren = tonmitte();
    zeichne();
  });
  fit.setAttribute('aria-label', 'Ganzes Muster und eigene Töne einpassen');
  zoomOut.disabled = zoomIn.disabled = fit.disabled = true;
  // Die drei Zahlenfelder der einen gewählten Note stehen in der Fußzeile.
  const werte=el('div','seq-notenwerte');
  const felder = {};
  for (const [name, text, min, max] of [['pitch','Ton',0,127],['dauer','Länge',1,256],['velocity','Anschlag',1,127]]) {
    const label = el('label', 'seq-notenwert', text);
    const input = el('input', ''); input.type = 'number'; input.min = String(min); input.max = String(max); input.step = '1';
    input.setAttribute('aria-label', `${text} der gewählten Note`);
    input.addEventListener('change', () => wertAendern(name, input.valueAsNumber));
    label.append(input); werte.append(label); felder[name] = input;
  }
  const viewport = el('div', 'seq-freies-raster');
  for (const [name, wert] of [['zeile',ZEILE],['taste',TASTE],['lineal',LINEAL],['tonraum',HALBTOENE*ZEILE]]) {
    viewport.style.setProperty(`--seq-${name}`, `${wert}px`);
  }
  viewport.tabIndex = 0; viewport.setAttribute('role', 'group');
  viewport.setAttribute('aria-label', 'Notenraster: Zeit von links nach rechts, Tonhöhe von unten nach oben');
  const flaeche = el('div', 'seq-notenflaeche');
  // Die Zeitmarken und die Marken darin bleiben verborgen; was der Startpunkt ist, sagt der Name des Knopfs.
  const lineal = el('div', 'seq-notenlineal');
  const koerper = el('div', 'seq-notenkoerper');
  const tasten = el('div', 'seq-notentasten');
  const plane = el('div', 'seq-notenplane');
  plane.tabIndex = -1;
  const kopf = el('div', 'seq-notenlauf'), kopfMarke = el('span', 'seq-notenlauf-marke');
  const einsetzMarke=el('span','seq-noteneinfuegemarke');einsetzMarke.setAttribute('aria-hidden','true');
  for (const e of [kopf, kopfMarke]) { e.hidden = true; e.setAttribute('aria-hidden','true'); }
  const rahmen = el('div', 'seq-notenrahmen'); rahmen.hidden = true;
  plane.append(kopf, rahmen);
  // Der Startpunkt: ein Fünfeck oben im Lineal und eine gestrichelte Linie über die Fläche - der Abspielkopf
  // trägt sein Dreieck unten und eine durchgezogene Linie. Zwei Formen an zwei Lagen, nicht nur zwei Farben.
  const ecke = el('span','seq-notenecke');
  const anfang = el('button','seq-start-anfang','Anfang'); anfang.type = 'button'; anfang.hidden = true;
  anfang.setAttribute('aria-keyshortcuts','Home'); ecke.append(anfang);
  const startMarke = el('span','seq-startmarke'), startLinie = el('div','seq-startlinie');
  for (const e of [startMarke, startLinie]) { e.hidden = true; e.setAttribute('aria-hidden','true'); }
  plane.append(startLinie);
  for (let pitch = 127; pitch >= 0; pitch--) {
    const taste = el('button', 'seq-klaviertaste', notenName(pitch));
    taste.type = 'button'; taste.tabIndex = -1;
    taste.dataset.schwarz = String(schwarzeTaste(pitch));
    taste.dataset.c = String(pitch % 12 === 0);
    taste.setAttribute('aria-label', `${notenName(pitch)} vorhören`);
    taste.addEventListener('pointerdown', e => {
      if (e.button !== 0 || !quelle || gesperrt) return;
      e.preventDefault(); vorhoeren(pitch, true);
      const aufheben = ende => {
        if (ende.type.startsWith('pointer') && ende.pointerId !== e.pointerId) return;
        vorhoeren(pitch, false); controller.abort();
      };
      const controller = new AbortController();
      for (const art of ['pointerup','pointercancel','blur','pagehide']) window.addEventListener(art, aufheben, {signal:controller.signal});
    });
    tasten.append(taste);
    const zeile = el('div', 'seq-notenzeile');
    zeile.dataset.schwarz = taste.dataset.schwarz; zeile.dataset.c = taste.dataset.c;
    zeile.style.top = `${(127-pitch)*ZEILE}px`; zeile.setAttribute('aria-hidden','true');
    plane.append(zeile);
  }
  koerper.append(plane, tasten); flaeche.append(lineal, koerper); viewport.append(flaeche);
  const velocity=el('div','seq-velocity');
  const velocityTitel=el('div','seq-velocity-titel');velocityTitel.title='Anschlag';
  try{velocityTitel.append(symbol('anschlag',16));}catch{/* kein SVG-Dokument */}
  velocityTitel.append(el('span','seq-velocity-skala','127\n1'));
  const velocityViewport=el('div','seq-velocity-viewport'),velocityPlane=el('div','seq-velocity-plane');
  velocityViewport.setAttribute('aria-label','Anschlagstärken der gewählten Spur');
  velocityViewport.append(velocityPlane);velocity.append(velocityTitel,velocityViewport);
  let rollFrame = null;
  // Ein Beobachter legt Breite und Höhe ab, das Rollereignis die Lage; gefragt wird
  // nur vor seiner ersten Meldung. Ohne Beobachter (die Modellproben) bleibt es beim
  // direkten Lesen.
  const beobachtet = typeof ResizeObserver === 'function';
  let ansicht = null;
  const messeAnsicht = () => (ansicht = {links:viewport.scrollLeft, oben:viewport.scrollTop,
    breite:viewport.clientWidth, hoehe:viewport.clientHeight});
  const lage = () => (!beobachtet || !ansicht) ? messeAnsicht() : ansicht;
  /** Nach einem eigenen Rollen (Einpassen, Zoom, Zentrieren) die Lage nachtragen. */
  const rollLage = () => { if (ansicht) { ansicht.links = viewport.scrollLeft; ansicht.oben = viewport.scrollTop; } };
  viewport.addEventListener('scroll',()=>{
    rollLage();
    velocityViewport.scrollLeft=viewport.scrollLeft;
    if (rollFrame === null) rollFrame = requestAnimationFrame(()=>{rollFrame=null;zeichne();});
  },{passive:true});
  const stand = el('p', 'seq-notenstand', 'Sequenzerprojekt laden …'); stand.setAttribute('role','status');
  host.className=`${host.className} seq-pianoeditor`.trim();
  const fuss = el('div', 'seq-notenfuss'); fuss.append(stand, werte, geisterLabel);
  host.replaceChildren(band, viewport, velocity, fuss);
  let quelle = null, rolle = null, auswahl = leeren(), vorschau = null;
  let schrittPx = 36, gesperrt = true, geste = false, pending = false, fehler = null, druck = null, dauer = 1;
  let quelleWartet = null, adresse = null, signatur = '';
  let kopfSchritt = null;
  let eingepasst = true, fitBreite = 0, fitSchritte = 0, zentrieren = null;
  let quellbereich=null;
  let werkzeug='zeichnen',rasterSchritt=1,einsetzSchritt=0,zwischenablage=null,velocityDruck=null;
  const kacheln = new Map(),velocityBalken=new Map();
  let fensterMarke = '', linealMarke = '';
  const fenster = () => { const a = lage(); return seqSichtfenster({left:a.links, top:a.oben,
    width:a.breite, height:a.hoehe, step:schrittPx, row:ZEILE, keys:TASTE, ruler:LINEAL}); };
  const ansichtsMarke = () => { const a = lage(); return [a.links,a.oben,a.breite,a.hoehe,schrittPx].join(':'); };
  const sichtbareRolle = r => ({...r, noten:r.noten.filter(n => n.trackId === r.trackId)});
  const sendeStand = text => { stand.textContent = text; };
  const speichert = () => schreibstatus ? schreibstatus() : pending;
  const feedback = () => speichert() ? 'saving' : fehler
    ?? (auftragsphase?.() === 'activating' ? 'activating' : geste || vorschau ? 'draft' : 'idle');
  let feedbackMarke = null;
  function zeichneFeedback() {
    const status=feedback(), busy=speichert(), phase=auftragsphase?.();
    const marke=`${status}:${geste}:${busy}:${pending}:${phase}`;
    if (marke===feedbackMarke) return;
    feedbackMarke=marke;
    host.dataset.seqStatus = status; host.dataset.seqGesture = String(geste);
    host.setAttribute('aria-busy', String(busy));
    if (pending) sendeStand(busy?'Wird gespeichert …':phase==='activating'
      ?'Noten gesichert · Wiedergabe wird vorbereitet …':'Auftrag wird vorbereitet …');
  }
  const punkt = e => {
    const rect = plane.getBoundingClientRect();
    return {schritt:(e.clientX - rect.left) / schrittPx, pitch:127 - Math.floor((e.clientY - rect.top) / ZEILE)};
  };
  function zeichne(r = vorschau ?? rolle) {
    zeichneFeedback();
    if (!r) return;
    pflegeAnsicht();
    const sicht = fenster();
    fensterMarke = ansichtsMarke();
    zeichneLineal(sicht);
    const sichtbar = sichtbareRolle(r);
    const ids = new Set();
    const gewaehlt = new Set(auswahl.ids);
    const fokus = document.activeElement;
    for (const n of r.noten) {
      const eigen = n.trackId === r.trackId;
      if (!eigen && !geister) continue;
      // Der Pointer-Capture gehört der Plane und überlebt das Ausblenden von Noten.
      if (!seqNoteImFenster(n,sicht) && fokus !== kacheln.get(n.id)) continue;
      ids.add(n.id);
      let k = kacheln.get(n.id);
      if (!k) {
        k = el('button', 'seq-notenblock'); k.type = 'button'; k.dataset.note = n.id;
        k.append(el('span','seq-notenname'), el('span','seq-notenkante'));
        plane.append(k); kacheln.set(n.id,k);
      }
      k.dataset.geist = String(!eigen); k.disabled = gesperrt || !eigen;
      k.dataset.gewaehlt = String(gewaehlt.has(n.id));
      k.tabIndex = eigen && n.id === auswahl.anker ? 0 : -1;
      k.style.left = `${n.schritt * schrittPx + 1}px`;
      k.style.top = `${(127 - n.pitch) * ZEILE + 1}px`;
      k.style.width = `${Math.max(8, n.dauer * schrittPx - 2)}px`;
      k.style.setProperty('--anschlag', String(n.velocity / 127));
      // Eine fremde Note trägt die Nummer ihres Kanals, nie einen Tonnamen.
      const kanal = eigen ? 0 : (quelle?.spuren?.findIndex(s => s.id === n.trackId) ?? -1) + 1;
      k.firstChild.textContent = eigen ? notenName(n.pitch) : kanal ? String(kanal).padStart(2,'0') : '';
      k.setAttribute('aria-hidden', String(!eigen));
      seqSperrHinweis(k,!eigen?'Note eines anderen Kanals – dessen Spur wählen.':'');
      k.setAttribute('aria-label', `${notenName(n.pitch)}, Schritt ${+(n.schritt+1).toFixed(3)}, Länge ${+n.dauer.toFixed(3)}, Anschlag ${n.velocity}`);
      k.setAttribute('aria-pressed', String(gewaehlt.has(n.id)));
    }
    for (const [id,k] of kacheln) if (!ids.has(id)) { k.remove(); kacheln.delete(id); }
    zeichneVelocity(sichtbar,sicht,gewaehlt);
    const n = r.noten.find(n => n.id === auswahl.anker);
    for (const [name,feld] of Object.entries(felder)) {
      feld.disabled = gesperrt || auswahl.ids.length !== 1;
      if (document.activeElement !== feld) feld.value = n ? String(n[name]) : '';
    }
    loeschen.disabled = gesperrt || !auswahl.ids.length;
    kopieren.disabled=gesperrt||geste||!auswahl.ids.length;
    duplizieren.disabled=kopieren.disabled;
    einfuegen.disabled=gesperrt||geste||!zwischenablage?.noten.length;
    werte.hidden=auswahl.ids.length!==1;
    rasterWahl.disabled=gesperrt||geste;
    for(const [id,k] of werkzeugKnoepfe){k.disabled=gesperrt||geste;k.setAttribute('aria-pressed',String(id===werkzeug));}
    viewport.dataset.werkzeug=werkzeug;
    zoomOut.disabled = zoomIn.disabled = fit.disabled = geste;
    // Die übergeordnete Projektsperre steht am Muster; die normalen Grenzen
    // dieser Werkzeugzeile brauchen ihren eigenen Grund und nächsten Griff.
    for (const [k,text] of [
      [kopieren,'Keine Noten gewählt – mit Auswählen Noten markieren.'],
      [duplizieren,'Keine Noten gewählt – mit Auswählen Noten markieren.'],
      [loeschen,'Keine Noten gewählt – mit Auswählen Noten markieren.'],
      [einfuegen,'Zwischenablage leer – Noten wählen und kopieren.']]) {
      seqSperrHinweis(k,k.disabled&&!gesperrt&&!geste?text:'');
    }
    fit.setAttribute('aria-pressed',String(eingepasst));
    viewport.dataset.noten = String(sichtbar.noten.length);
    viewport.dataset.auswahl = String(auswahl.ids.length);
    // Fuß ohne Dauerhilfe: die Zahl der Noten, bei Auswahl deren Werte; bei 0 Noten der Leerzustand.
    if (!gesperrt && !geste) sendeStand(auswahl.ids.length
      ? `${auswahl.ids.length} gewählt · ${n ? notenName(n.pitch) : ''}`
      : sichtbar.noten.length ? `${sichtbar.noten.length} Noten` : 'Klick setzt eine Note');
  }
  function zeichneVelocity(r,sicht,gewaehlt) {
    const ids=new Set();
    for(const n of r.noten){
      if(!seqVelocityImFenster(n,sicht) && document.activeElement!==velocityBalken.get(n.id))continue;
      ids.add(n.id);let balken=velocityBalken.get(n.id);
      if(!balken){
        balken=el('button','seq-velocity-balken');balken.type='button';balken.dataset.note=n.id;
        balken.setAttribute('role','slider');balken.setAttribute('aria-valuemin','1');balken.setAttribute('aria-valuemax','127');
        balken.setAttribute('aria-orientation','vertical');velocityPlane.append(balken);velocityBalken.set(n.id,balken);
      }
      balken.disabled=gesperrt;
      balken.style.left=`${n.schritt*schrittPx}px`;
      balken.style.setProperty('--velocity',String(n.velocity/127));
      balken.dataset.gewaehlt=String(gewaehlt.has(n.id));
      balken.setAttribute('aria-valuenow',String(n.velocity));
      balken.setAttribute('aria-label',`Anschlag ${notenName(n.pitch)}, Schritt ${+(n.schritt+1).toFixed(3)}`);
    }
    for(const [id,b] of velocityBalken)if(!ids.has(id)){b.remove();velocityBalken.delete(id);}
  }
  function masse() {
    const schritte = rolle?.schritte ?? 16;
    flaeche.style.width = `${TASTE + schritte * schrittPx}px`;
    plane.style.width = `${schritte * schrittPx}px`;
    flaeche.style.setProperty('--schritt', `${schrittPx}px`);
    flaeche.style.setProperty('--raster',`${schrittPx*rasterSchritt}px`);
    velocityPlane.style.width=`${schritte*schrittPx}px`;
    velocityPlane.style.setProperty('--schritt',`${schrittPx}px`);
    const breiteJetzt=lage().breite;
    if(breiteJetzt>TASTE)velocityViewport.style.width=`${breiteJetzt-TASTE}px`;
    linealMarke = '';
    zeichneLineal(fenster());
    einsetzMarke.style.transform=`translateX(${einsetzSchritt*schrittPx}px)`;
    zeichneKopf();
  }
  function zeichneLineal(sicht) {
    const schritte = rolle?.schritte ?? 16;
    const marken = seqLinealImFenster(schritte,sicht);
    const key = `${schritte}:${schrittPx}:${marken[0]?.step}:${marken.length}:${marken[0]?.width}`;
    if(key===linealMarke)return;
    linealMarke=key;
    // Die Ecke mit „Anfang“ bleibt dasselbe Element.
    const anfangFokus = document.activeElement === anfang;
    lineal.replaceChildren(ecke);
    for (const {step:s,width} of marken) {
      const marke = el('span','seq-notenzeit', s % 16 === 0 ? String(Math.floor(s/16)+1)
        : s % 4 === 0 ? `${Math.floor(s/16)+1}.${s%16/4+1}` : '');
      marke.setAttribute('aria-hidden','true');
      marke.dataset.takt = String(s % 16 === 0); marke.dataset.viertel = String(s % 4 === 0);
      marke.style.position='absolute'; marke.style.top='0'; marke.style.left=`${TASTE+s*schrittPx}px`;
      marke.style.width = `${width}px`; lineal.append(marke);
    }
    lineal.append(einsetzMarke,kopfMarke,startMarke);
    if (anfangFokus) anfang.focus({preventScroll:true});
  }
  function tonmitte() {
    const noten = sichtbareRolle(rolle).noten;
    if (!noten.length) return 36; // C2, passend zum Bass statt zum oberen MIDI-Ende.
    let tief = 127, hoch = 0;
    for (const n of noten) { tief = Math.min(tief,n.pitch); hoch = Math.max(hoch,n.pitch); }
    return Math.round((tief+hoch)/2);
  }
  function pflegeAnsicht() {
    if (!rolle || geste) return false;
    const {breite, hoehe} = lage();
    // Verborgene Tabs haben keine messbare Fläche. Den Auftrag behalten,
    // bis die bestehende Zeichenschleife die sichtbare Fläche erreicht.
    if (!(breite > TASTE && hoehe > LINEAL)) return false;
    const velocityBreite=`${breite-TASTE}px`;
    if(velocityViewport.style.width!==velocityBreite)velocityViewport.style.width=velocityBreite;
    let geaendert = false;
    if (eingepasst && (fitBreite !== breite || fitSchritte !== rolle.schritte)) {
      schrittPx = Math.max(1,(breite-TASTE)/rolle.schritte);
      fitBreite = breite; fitSchritte = rolle.schritte;
      masse(); viewport.scrollLeft = 0; geaendert = true;
    }
    if(quellbereich){
      const von=zeitBeats(quellbereich.start,rolle.ppq)*4,bis=zeitBeats(quellbereich.end,rolle.ppq)*4;
      eingepasst=false;
      schrittPx=begrenze((breite-TASTE)/Math.max(16,bis-von),1,192);
      const noten=sichtbareRolle(rolle).noten.filter(n=>n.schritt<bis&&n.schritt+n.dauer>von);
      auswahl={ids:noten.map(n=>n.id),anker:noten[0]?.id??null};
      if(noten.length)zentrieren=noten[0].pitch;
      quellbereich=null;masse();viewport.scrollLeft=von*schrittPx;geaendert=true;
    }
    let gerollt = geaendert;
    if (zentrieren !== null) {
      viewport.scrollTop = begrenze((127-zentrieren+0.5)*ZEILE-(hoehe-LINEAL)/2,
        0, Math.max(0,LINEAL+HALBTOENE*ZEILE-hoehe));
      zentrieren = null; gerollt = true;
    }
    if (gerollt) { rollLage(); velocityViewport.scrollLeft=viewport.scrollLeft; }
    return geaendert;
  }
  function zeichneKopf() {
    const sichtbar = rolle && Number.isFinite(kopfSchritt) && kopfSchritt >= 0 && kopfSchritt < rolle.schritte;
    kopf.hidden = kopfMarke.hidden = !sichtbar;
    if (sichtbar) {
      const position = `translateX(${kopfSchritt * schrittPx}px)`;
      if (kopf.style.transform !== position) kopf.style.transform = kopfMarke.style.transform = position;
    }
  }
  /**
   * Mitlaufen, wie der Schnitt (`schnitt.js`, Schalter „Mitlaufen“): Läuft der Kopf aus dem Bild, blättert die
   * Fläche um, mit einem Zehntel Vorlauf — nicht mitziehen, das macht seekrank. Die Anschlagspur zieht mit. Steht
   * die Fläche schon so weit, wie sie kann (eingepasst, Musterende), wird nichts geschrieben; der Schalter wird
   * erst dann gefragt.
   */
  function folgeKopf() {
    if (!rolle || geste || !Number.isFinite(kopfSchritt) || kopfSchritt < 0 || kopfSchritt >= rolle.schritte) return;
    const a = lage(), breite = a.breite - TASTE, x = kopfSchritt * schrittPx;
    // Ein verborgenes Studio hat keine Fläche (pflegeAnsicht wartet genauso).
    if (!(breite > 0) || (x >= a.links && x <= a.links + breite - Math.min(24, breite / 4))) return;
    const ziel = begrenze(x - breite * 0.1, 0, Math.max(0, rolle.schritte * schrittPx - breite));
    // Unter einem Pixel ist kein Umblättern: Der Browser rundet die Rolllage, ein Vergleich auf Gleichheit schriebe
    // am Musterende in jedem Bild dieselbe Lage.
    if (Math.abs(ziel - a.links) < 1 || !mitlaufen()) return;
    viewport.scrollLeft = ziel; rollLage(); velocityViewport.scrollLeft = viewport.scrollLeft;
  }
  function zoom(richtung) {
    if (!rolle || geste) return;
    const alt = schrittPx;
    eingepasst = false;
    const fitMass = fitSchritte > 0 ? (fitBreite-TASTE)/fitSchritte : 36;
    schrittPx = begrenze(schrittPx * (richtung > 0 ? 1.25 : 0.8), 1, Math.max(192,fitMass*4));
    const position = viewport.scrollLeft / alt;
    masse(); viewport.scrollLeft = position * schrittPx;velocityViewport.scrollLeft=viewport.scrollLeft; rollLage(); zeichne();
  }
  const rasterZeit = s => Math.floor(s/rasterSchritt)*rasterSchritt;
  const rasterDelta = s => Math.round(s/rasterSchritt)*rasterSchritt;
  function noteSetzen(r,schritt,pitch,laenge=dauer) {
    const start=begrenze(rasterZeit(schritt),0,Math.max(0,r.schritte-(r.ppq?4/r.ppq:1)));
    const neu=setzen(r,start,begrenze(pitch,0,127),1,100);
    if(neu===r)return r;
    const fertig=notenWerte(neu,neu.noten.at(-1).id,{dauer:Math.max(rasterSchritt,laenge)});
    const n=fertig.noten.at(-1),instrument=quelle.spuren?.find(s=>s.id===r.trackId)?.content?.instrument;
    n.original={id:n.id,trackId:r.trackId,start:schritteZeit(n.schritt,r.ppq),duration:schritteZeit(n.dauer,r.ppq),
      pitch:n.pitch,velocity:n.velocity,releaseVelocity:0,mode:instrument?.noteMode==='oneShot'?'oneShot':'gate',ratchet:1,originalStart:null};
    return fertig;
  }
  function zeitVerschieben(r,ids,ds,dp=0,laenge=false) {
    const betroffen=r.noten.filter(n=>ids.includes(n.id));if(!betroffen.length)return r;
    if(ds===0&&dp===0)return r;
    if(!laenge)ds=begrenze(ds,-Math.min(...betroffen.map(n=>n.schritt)),
      Math.min(...betroffen.map(n=>Math.max(0,r.schritte-n.schritt-n.dauer))));
    dp=begrenze(dp,-Math.min(...betroffen.map(n=>n.pitch)),127-Math.max(...betroffen.map(n=>n.pitch)));
    return {...r,noten:r.noten.map(n=>ids.includes(n.id)?{...n,
      schritt:n.schritt+(laenge?0:ds),pitch:n.pitch+dp,
      dauer:laenge?begrenze(n.dauer+ds,r.ppq?4/r.ppq:1,r.schritte-n.schritt):n.dauer}:n)};
  }
  function kopiere() {
    if(gesperrt||geste)return;
    const ids=new Set(auswahl.ids),noten=notenAusRolle(rolle).filter(n=>ids.has(n.id)&&n.trackId===rolle.trackId);
    if(!noten.length)return;
    const start=noten.reduce((a,n)=>{const s=zeitEinheiten(n.start);return s<a?s:a;},zeitEinheiten(noten[0].start));
    zwischenablage={noten:structuredClone(noten),start};zeichne();sendeStand(`${noten.length} Noten kopiert`);
  }
  function einfuegenBei(schritt,ablage=zwischenablage) {
    if(!ablage||gesperrt||geste||!rolle)return;
    const versatz=zeitEinheiten(schritteZeit(schritt,rolle.ppq))-ablage.start;
    const ende=zeitEinheiten(schritteZeit(rolle.schritte,rolle.ppq)),SUB=4294967296n;
    if(ablage.noten.some(n=>zeitEinheiten(n.start)+versatz<0n||zeitEinheiten(n.start)+versatz>=ende)){
      sendeStand('Für diese Kopie ist hinter der Einfügemarke nicht genug Platz – Einfügemarke nach vorn setzen oder Muster verlängern.');return;
    }
    let zaehler=rolle.zaehler;
    const spielweise=quelle.spuren?.find(s=>s.id===rolle.trackId)?.content?.instrument?.noteMode==='oneShot'?'oneShot':'gate';
    const noten=ablage.noten.map(original=>{
      const id=`${rolle.idBasis??'ui-note'}:${++zaehler}`,zeit=zeitEinheiten(original.start)+versatz;
      const o={...structuredClone(original),id,trackId:rolle.trackId,start:{tick:Number(zeit/SUB),subTick:Number(zeit%SUB)},
        mode:original.trackId===rolle.trackId?original.mode:spielweise};
      return {id,trackId:rolle.trackId,schritt:zeitBeats(o.start,rolle.ppq)*4,dauer:zeitBeats(o.duration,rolle.ppq)*4,
        pitch:o.pitch,velocity:o.velocity,original:o};
    });
    auswahl={ids:noten.map(n=>n.id),anker:noten[0].id};
    void schreibe({...rolle,zaehler,noten:[...rolle.noten,...noten]});
  }
  function dupliziere() {
    if(gesperrt||geste||!auswahl.ids.length)return;
    kopiere();if(!zwischenablage)return;
    const ende=Math.max(...rolle.noten.filter(n=>auswahl.ids.includes(n.id)).map(n=>n.schritt+n.dauer));
    einfuegenBei(Math.ceil(ende/rasterSchritt)*rasterSchritt);
  }
  function selection(neu) { auswahl = neu; zeichne(); }
  async function schreibe(neu) {
    if (!rolle || gesperrt || geste || !neu || gleich(neu, rolle)) return;
    const alt = rolle; gesperrt = true; pending = true; fehler = null; vorschau = neu; zeichne();
    try {
      const gelesen = await aendern(neu, quelle);
      pending = false; gesperrt = false; vorschau = null; quelleWartet=null; quelleSetzen(gelesen, true);
    } catch (e) {
      // Der Entwurf bleibt sichtbar und kann nach erneutem Holen gezielt
      // bearbeitet werden; ein Konflikt überschreibt keinen fremden Stand.
      rolle = alt; vorschau = neu; gesperrt = true; pending = false;
      fehler = e.status === 409 ? 'conflict' : 'error';
      zeichne(); sendeStand(`${e.message} · Entwurf erhalten. Projekt erneut laden.`);
    }
  }
  async function fahreVerlauf(tat) {
    if (gesperrt || geste) return;
    gesperrt = true; pending = true; fehler = null; zeichne();
    try { quelleSetzen(await verlauf(tat), true); }
    catch(e) { pending = false; gesperrt = false; fehler = e.status === 409 ? 'conflict' : 'error'; zeichne(); sendeStand(e.message); }
  }
  function wertAendern(name, wert) {
    if (gesperrt || !Number.isFinite(wert) || auswahl.ids.length !== 1) return;
    const n = rolle.noten.find(n => n.id === auswahl.anker); if (!n) return;
    let neu = rolle;
    if (name === 'pitch') neu = zeitVerschieben(rolle,auswahl.ids,0,Math.round(wert)-n.pitch);
    if (name === 'dauer') {
      // Die Zahl benennt eine absolute Länge; der Ziehgriff rundet dagegen
      // seinen Versatz und würde den alten Bruchteil daran hängen lassen.
      const dauer = begrenze(rolle.ppq?wert:Math.round(wert), rolle.ppq ? 4 / rolle.ppq : 1, rolle.schritte - n.schritt);
      neu = {...rolle, noten:rolle.noten.map(note => note.id === n.id ? {...note, dauer} : note)};
    }
    if (name === 'velocity') neu = velocitySetzen(rolle, n.id, wert);
    void schreibe(neu);
  }
  plane.addEventListener('pointerdown', e => {
    if (e.button !== 0 || gesperrt || geste || !rolle) return;
    druck = e;
    getSelection()?.removeAllRanges();
  });
  ziehe(plane, {
    aktiv: () => !gesperrt && !!rolle,
    schwelle:4, einheit:1,
    rollen: {
      element:viewport,
      kanten: () => { const r=viewport.getBoundingClientRect(); return {links:r.left+TASTE,rechts:r.right,oben:r.top+LINEAL,unten:r.bottom}; },
      tempo: (p,a,b) => p<a+28 ? -Math.min(600,(a+28-p)*12) : p>b-28 ? Math.min(600,(p-b+28)*12) : 0,
    },
    lies() {
      const e = druck; druck=null; if (!e) return null;
      const p = punkt(e), k = e.target.closest('.seq-notenblock');
      const n = k && rolle.noten.find(n => n.id === k.dataset.note && n.trackId === rolle.trackId);
      const vorher = auswahl;
      let art = werkzeug==='loeschen'?'loeschen':'setzen';
      if (n && art!=='loeschen') {
        const anschlag=werkzeug==='zeichnen'&&e.shiftKey&&!e.ctrlKey&&!e.metaKey;
        if (!auswahl.ids.includes(n.id) || e.ctrlKey || e.metaKey || (e.shiftKey&&!anschlag)) {
          auswahl = klick(auswahl,n.id,{strg:e.ctrlKey||e.metaKey,umschalt:e.shiftKey&&!anschlag},alsClips(sichtbareRolle(rolle)));
        }
        art = anschlag?'velocity':e.target.closest('.seq-notenkante') ? 'laenge' : 'verschieben';
      } else if (art!=='loeschen'&&(werkzeug==='auswaehlen'||e.ctrlKey||e.metaKey||e.shiftKey)) art = 'rahmen';
      einsetzSchritt=begrenze(rasterZeit(p.schritt),0,Math.max(0,rolle.schritte-rasterSchritt));
      einsetzMarke.style.transform=`translateX(${einsetzSchritt*schrittPx}px)`;
      geste = true; fehler = null; zeichne();
      const neu=art==='loeschen'&&n?entfernen(rolle,[n.id]):rolle;
      return {rolle, auswahl, vorher, p, n, art, neu, geloescht:new Set(art==='loeschen'&&n?[n.id]:[]),strg:e.ctrlKey||e.metaKey,
        umschalt:e.shiftKey, anfangX:e.clientX, anfangY:e.clientY};
    },
    bewege(z, dx, dy) {
      const ds = rasterDelta(dx / schrittPx), dp = -Math.round(dy / ZEILE);
      let neu = z.rolle;
      if (z.art === 'verschieben') neu = zeitVerschieben(z.rolle,z.auswahl.ids,ds,dp);
      if (z.art === 'laenge') neu = zeitVerschieben(z.rolle,z.auswahl.ids,ds,0,true);
      if (z.art === 'velocity') {
        for(const n of z.rolle.noten.filter(n=>z.auswahl.ids.includes(n.id)))neu=velocitySetzen(neu,n.id,n.velocity-Math.round(dy/2));
      }
      if (z.art === 'setzen') {
        neu = noteSetzen(z.rolle,z.p.schritt,z.p.pitch,Math.max(rasterSchritt,ds+rasterSchritt));
      }
      if(z.art==='loeschen'){
        const s=z.p.schritt+dx/schrittPx,p=z.p.pitch-Math.round(dy/ZEILE);
        const ids=z.rolle.noten.filter(n=>n.trackId===z.rolle.trackId&&n.pitch===p&&n.schritt<=s&&n.schritt+n.dauer>s).map(n=>n.id);
        for(const id of ids)z.geloescht.add(id);
        neu=entfernen(z.rolle,[...z.geloescht]);
      }
      return {...z, neu, dx, dy};
    },
    vorschau(z, laeuft, info) {
      if (info.abgebrochen) { vorschau = null; auswahl = z.vorher; rahmen.hidden = true; geste = false; zeichne(); wartendeQuelle(); return; }
      if (z.art === 'rahmen') {
        const r = {schrittVon:z.p.schritt, schrittBis:z.p.schritt+(z.dx??0)/schrittPx, pitchVon:z.p.pitch, pitchBis:z.p.pitch-(z.dy??0)/ZEILE};
        auswahl = marquee(z.vorher, imRahmen(sichtbareRolle(z.rolle),r), {strg:z.strg});
        rahmen.hidden = false;
        Object.assign(rahmen.style, {left:`${Math.min(r.schrittVon,r.schrittBis)*schrittPx}px`, top:`${(127-Math.max(r.pitchVon,r.pitchBis))*ZEILE}px`, width:`${Math.abs(z.dx??0)}px`, height:`${Math.abs(z.dy??0)+ZEILE}px`});
      } else vorschau = z.neu ?? z.rolle;
      zeichne();
    },
    ablegen(z, info) {
      geste = false; rahmen.hidden = true; vorschau = null;
      if (z.art === 'rahmen') { if(!info.bewegt&&!z.strg)auswahl=leeren();zeichne();wartendeQuelle();return; }
      let neu = info.bewegt ? z.neu : z.rolle;
      if(z.art==='loeschen')neu=z.neu;
      if (z.art === 'setzen' && !info.bewegt) neu = noteSetzen(z.rolle,z.p.schritt,z.p.pitch);
      if (z.art === 'setzen' && neu !== z.rolle) {
        const n = neu.noten.at(-1); auswahl = {ids:[n.id],anker:n.id}; dauer = n.dauer;
      } else if (!info.bewegt && z.n && !z.strg && !z.umschalt) auswahl = {ids:[z.n.id],anker:z.n.id};
      plane.focus({preventScroll:true});
      void schreibe(neu); zeichne();
      wartendeQuelle();
    },
  });
  function wartendeQuelle() {
    if(quelleWartet&&!gesperrt&&!geste){const q=quelleWartet;quelleWartet=null;quelleSetzen(q);}
  }
  velocityPlane.addEventListener('pointerdown',e=>{
    if(e.button!==0||gesperrt||geste||!rolle)return;
    velocityDruck=e;
  });
  ziehe(velocityPlane,{
    aktiv:()=>!gesperrt&&!!rolle,einheit:1,schwelle:2,
    lies(){
      const e=velocityDruck;velocityDruck=null;if(!e)return null;
      const id=e.target.closest('.seq-velocity-balken')?.dataset.note;
      const n=rolle.noten.find(n=>n.id===id&&n.trackId===rolle.trackId);if(!n)return null;
      const vorher=auswahl;
      if(!auswahl.ids.includes(id))auswahl={ids:[id],anker:id};
      const rect=velocityPlane.getBoundingClientRect(),hoehe=Math.max(1,rect.bottom-rect.top);
      const ziel=begrenze(Math.round((rect.bottom-e.clientY)/hoehe*127),1,127);
      let neu=rolle;
      for(const note of rolle.noten.filter(note=>auswahl.ids.includes(note.id)))neu=velocitySetzen(neu,note.id,note.velocity+ziel-n.velocity);
      geste=true;fehler=null;vorschau=neu;zeichne();
      return {rolle,neu,vorher,ids:[...auswahl.ids],n,ziel,hoehe};
    },
    bewege(z,dx,dy){
      let neu=z.rolle;
      for(const n of z.rolle.noten.filter(n=>z.ids.includes(n.id)))neu=velocitySetzen(neu,n.id,n.velocity+z.ziel-z.n.velocity-Math.round(dy/z.hoehe*127));
      return {...z,neu};
    },
    vorschau(z,laeuft,info){
      if(info.abgebrochen){geste=false;vorschau=null;auswahl=z.vorher;zeichne();wartendeQuelle();return;}
      vorschau=z.neu;zeichne();
    },
    ablegen(z){
      geste=false;vorschau=null;void schreibe(z.neu);zeichne();wartendeQuelle();
    },
  });
  velocityPlane.addEventListener('keydown',e=>{
    const id=e.target.closest('.seq-velocity-balken')?.dataset.note;
    const n=rolle?.noten.find(n=>n.id===id&&n.trackId===rolle.trackId);
    const delta={ArrowUp:1,ArrowDown:-1,PageUp:10,PageDown:-10}[e.key];
    if(!n||gesperrt||geste||(!delta&&!['Home','End'].includes(e.key)))return;
    e.preventDefault();e.stopImmediatePropagation();
    void schreibe(velocitySetzen(rolle,id,e.key==='Home'?1:e.key==='End'?127:n.velocity+delta));
  },true);
  plane.addEventListener('contextmenu', e => {
    e.preventDefault(); if (gesperrt || geste) return;
    const id = e.target.closest('.seq-notenblock')?.dataset.note;
    if (id && rolle.noten.some(n => n.id===id && n.trackId===rolle.trackId)) void schreibe(entfernen(rolle,[id]));
  });
  viewport.addEventListener('dragstart', e => e.preventDefault());
  // Der Startpunkt: Ein Klick ins Lineal setzt ihn auf die nächste Linie des eingestellten Rasters; im Lauf
  // springt dadurch nichts. Der Doppelklick nimmt ihn zurück an den Anfang - seine zwei Klicks davor setzen
  // dieselbe Stelle zweimal.
  lineal.addEventListener('click', e => {
    if (!rolle || e.button !== 0 || e.target.closest('.seq-notenecke')) return;
    const s = seqStartpunktRasten((e.clientX - plane.getBoundingClientRect().left) / schrittPx, rasterSchritt, rolle.schritte);
    if (s !== null) startpunktSetzen(s);
  });
  lineal.addEventListener('dblclick', e => { if (rolle && !e.target.closest('.seq-notenecke')) startpunktSetzen(null); });
  anfang.addEventListener('click', () => {
    // Der Knopf verschwindet mit dem Startpunkt; der Fokus geht an die Fläche statt an <body>.
    const fokus = document.activeElement === anfang;
    startpunktSetzen(null);
    if (fokus) viewport.focus({preventScroll:true});
  });
  let startSchritt = null, startStand = '';
  /** Zeichnet nur bei Änderung: Der Editor reicht den Startpunkt in jedem Bild (wie den Abspielkopf). Die Lage
   * rechnet das CSS aus `--start` und `--schritt`, darum folgt sie dem Zoom ohne eigenen Aufruf. */
  function zeichneStart() {
    const sichtbar = !!rolle && startSchritt !== null && startSchritt < rolle.schritte;
    const neu = `${startSchritt}:${sichtbar}`;
    if (neu === startStand) return;
    startStand = neu;
    startMarke.hidden = startLinie.hidden = !sichtbar;
    if (sichtbar) for (const e of [startMarke, startLinie]) e.style.setProperty('--start', String(startSchritt));
    anfang.hidden = startSchritt === null;
    anfang.setAttribute('aria-label', startSchritt === null ? 'Startpunkt am Anfang'
      : `Startpunkt Takt ${seqStartpunktText(startSchritt)} – zurück an den Anfang`);
  }
  host.addEventListener('keydown', e => {
    if (e.target.closest('input,select,textarea,[contenteditable]')) return;
    if(e.target.closest('.seq-velocity-balken')&&['ArrowUp','ArrowDown','ArrowLeft','ArrowRight','PageUp','PageDown','Home','End'].includes(e.key))return;
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    if (gesperrt || !rolle || geste) return;
    if (mod && ['z','y','a','c','v','d'].includes(k)) {
      e.preventDefault(); e.stopImmediatePropagation();
      if (k==='a') selection({ids:sichtbareRolle(rolle).noten.map(n=>n.id),anker:sichtbareRolle(rolle).noten[0]?.id??null});
      else if(k==='c')kopiere();
      else if(k==='v')einfuegenBei(einsetzSchritt);
      else if(k==='d')dupliziere();
      else void fahreVerlauf(k==='y'||e.shiftKey?'wiederholen':'rueckgaengig');
      return;
    }
    if (e.key==='Escape' && !geste) { e.preventDefault(); selection(leeren()); return; }
    // W, E, R wählen das Werkzeug wie in der Leinwandrolle.
    const taste=!mod&&!e.altKey&&!e.shiftKey?{w:'zeichnen',e:'auswaehlen',r:'loeschen'}[k]:undefined;
    if (taste) { e.preventDefault(); e.stopImmediatePropagation(); werkzeug=taste; zeichne(); return; }
    if (['Delete','Backspace'].includes(e.key)) { e.preventDefault(); e.stopImmediatePropagation(); void schreibe(entfernen(rolle,auswahl.ids)); return; }
    if (!geste && ['ArrowLeft','ArrowRight','ArrowUp','ArrowDown'].includes(e.key)) {
      e.preventDefault(); e.stopImmediatePropagation();
      const dx = e.key==='ArrowRight'?rasterSchritt:e.key==='ArrowLeft'?-rasterSchritt:0;
      const dy = e.key==='ArrowUp'?1:e.key==='ArrowDown'?-1:0;
      void schreibe(zeitVerschieben(rolle,auswahl.ids,dx,dy,!!(e.shiftKey&&dx)));
    }
  }, true);
  plane.addEventListener('focusin', e => {
    const id=e.target.closest('.seq-notenblock')?.dataset.note;
    if (id && !geste && !auswahl.ids.includes(id)) selection({ids:[id],anker:id});
  });
  function quelleSetzen(q, erzwingen = false) {
    if (!q) return;
    if (geste) { quelleWartet = q; return; }
    if (pending && !erzwingen) { quelleWartet = q; return; }
    if (gesperrt && vorschau && !erzwingen) { quelleWartet = q; return; }
    const key = `${q.projekt}:${q.muster.id}:${q.trackId}`;
    const sig = JSON.stringify([q.muster.notes,q.muster.length,q.revision,q.trackId]);
    if (!erzwingen && key===adresse && sig===signatur) return;
    const musterWechsel = quelle?.projekt !== q.projekt || quelle?.muster.id !== q.muster.id;
    const neu = structuredClone(q.rolle);
    if (quelle && (quelle.projekt !== q.projekt || quelle.adresse !== q.adresse)) zwischenablage=null;
    quelle = q; rolle = neu; gesperrt = false; pending = false; fehler = null; vorschau = null; signatur=sig;
    felder.dauer.min=String(rolle.ppq?4/rolle.ppq:1);felder.dauer.max=String(rolle.schritte);felder.dauer.step=rolle.ppq?'any':'1';
    auswahl = key===adresse ? beschneiden(auswahl,alsClips(sichtbareRolle(rolle))) : leeren();
    if (key!==adresse) {
      einsetzSchritt=0;
      zentrieren = tonmitte();
      if (musterWechsel) {
        eingepasst = true; fitBreite = 0;
      }
    }
    masse(); zeichne();
    adresse=key;
  }
  zeichneFeedback();
  // Größe ändert sich außerhalb der Zeichenschleife: Der Beobachter legt sie
  // ab, hält die Anschlagspur auf derselben Lage und zeichnet nur bei Bedarf.
  if (beobachtet) new ResizeObserver(() => {
    messeAnsicht();
    if (ansicht.breite > 0) velocityViewport.scrollLeft = ansicht.links;
    if (rolle && !geste && (pflegeAnsicht() || ansichtsMarke() !== fensterMarke)) zeichne();
  }).observe(viewport);
  return {quelle:quelleSetzen, zeichneStatus:zeichneFeedback, sperren(text) {gesperrt=true; zeichne(); sendeStand(text);},
    bereichZeigen(bereich){
      if(!rolle||geste||pending||zeitEinheiten(bereich.start)<0n||zeitEinheiten(bereich.end)<=zeitEinheiten(bereich.start)
          ||zeitEinheiten(bereich.end)>zeitEinheiten(quelle.muster.length))return false;
      quellbereich=structuredClone(bereich);zeichne();return true;
    },
    auswaehlen(ids) {
      if(!rolle||geste||pending)return;
      const own=new Set(rolle.noten.filter(n=>n.trackId===rolle.trackId).map(n=>n.id)),selected=ids.filter(id=>own.has(id));
      selection({ids:selected,anker:selected[0]??null});
    },
    zeichne() { if (pflegeAnsicht() || (rolle && ansichtsMarke()!==fensterMarke)) zeichne(); },
    abspielkopf(schritt) { kopfSchritt = schritt; folgeKopf(); zeichneKopf(); },
    /** Der Startpunkt des gezeigten Musters in Sechzehnteln, `null` = am Anfang. */
    startpunkt(schritt) { startSchritt = Number.isFinite(schritt) && schritt >= 0 ? schritt : null; zeichneStart(); },
    auswahl: () => [...auswahl.ids],
    zustand: () => ({geste,pending,entwurf:!!vorschau,status:feedback()}),
  };
}
