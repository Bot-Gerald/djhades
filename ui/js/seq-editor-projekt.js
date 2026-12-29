import { effektTat, kanalMitSeriellenEffekten, nurWertAenderung } from './effektfolge-modell.js';
import { fxKennung } from './effekt-fahrt.js';
import { erstelleSeqProjektClient, seqAdresse, seqBesitzer, seqMusterLaenge, seqMitMusterLaenge, seqKontextText, seqKontextTitel, seqProjektAnzeige, seqQuellbereichPruefen, seqKlangHinweiseJeSpur, seqKlangFehlt, seqStilleSpuren, seqStilleBaenke, seqStillerSatz, klangSchluessel, seqQuelle } from './seq-projekt.js';
import { ruesteSeqNotenraster } from './seq-notenraster.js';
import { stelleWahl } from './leichte-anzeige.js';
import { ruesteSeqSchrittraster, seqSchrittName } from './seq-schrittraster.js';
import { spurNamen } from './seq-mixer-modell.js';
import { ruesteSeqAbschnitte } from './seq-abschnitte.js';
import { laufBindungNachKlangTat, laufBindungAusMeldung } from './seq-abspielkopf.js';
import { erstelleLiveAnzeige } from './seq-live-lage.js';
import { seqStartTakt, seqStartpunktText, seqWeiterTakt } from './seq-startpunkt.js';
import { tonGewechselt, tonSatz, tonStand } from './seq-tonwechsel.js';
import { seqMusterKopieren, seqMusterLeeren, seqMusterVerdoppeln, seqKetteSetzen, seqFreieNotenAnhaengen, seqFreiePlaetze, seqEingefroren, seqStueckOhneNoten, seqNeuerName, seqMusterAnlegen } from './seq-musterwerkzeuge.js';
import { erstelleSeqFreieAufnahme } from './seq-freie-aufnahme.js';
import { seqZeitlinieAktivieren, seqZeitlinieStopp, seqKreis, seqStop, seqRendern, exportAbbrechen, SEQ_MAX_STIMMEN } from './protocol.js';
import { kreisAnKachel, ruesteKreis } from './seq-kreis.js';
import { sliceGemerkt, sliceVergessen } from './seq-adresse.js';
import { seqSperre, seqWechselSperre, seqSperrSatz, seqSperrKnoepfe, seqSperreSichtbar } from './seq-sperre.js';
import { seqTransportWahl, seqTransportGriff, seqTransportGesperrt } from './seq-transport.js';
import { seqKlangAbzweigen, seqKlangKurz, seqKlangSpuren, seqKlangText } from './seq-varianten-modell.js';
import { seqVarianteBewerten, seqMusterBewerten, seqExportMerken } from './seq-varianten-familie.js';
import { ruesteSeqVariantenBrowser } from './seq-variantenbrowser.js';
import { ruesteSeqStaende, standName } from './seq-staende.js';
import { erstelleProjektwahl, freierProjektName, kopieName, projektName } from './seq-projektwahl.js';
import { erstelleStartgruppe, erstelleStartweg, liesVerzeichnis } from './startprojekte.js';

import { ruesteSeqArchiv } from './seq-archiv-bedienung.js';
import { seqLaengeAusTakten, seqTakteHoechstens } from './seq-laenge.js';
import { ruesteSeqAuswahl } from './seq-auswahl-bedienung.js';
import { fokusParken } from './fokus-parken.js';
import { nachDemBild } from './leerlauf.js';
import { erstelleTastenrecht } from './tastenrecht.js';
import { schreibeWieStueck } from './tonart.js';
import { ohneSeitenzoom } from './rad-regel.js';
import { musterKlangWahl } from './seq-musterklang-menue.js';
import { erstelleStimmenLive } from './stimme-live.js';
import { erstelleStueckHoeren } from './stueck-hoeren.js';
import { sendeBefehl } from './websocket.js';
import { erstelleSchreibweg, notenTeilAusRolle } from './seq-schreibweg.js';
import { erstellePapierkorbWeg } from './seq-geloescht.js';
import { erstelleOrt } from './seq-ort.js';
import { geraeteListe } from './seq-geraete-rack.js';
import { fundamentBefehle, fundamentStellen, kickUndBass } from './klangprobe.js';
import { tonartVon } from './tonart.js';
import { erstelleSpurpegel } from './seq-spurpegel.js';
import { pegelmessung } from './seq-pegelmessung.js';
import { fahrtQuelleMelden, fahrtRegler } from './seq-fahrtbahn.js';
import { KETTE_MAX_GLIEDER, ruesteKettenleiste } from './seq-kettenleiste.js';
import { symbol } from './symbole.js';
import { studioNamen, meldungKlartext, meldungOrt, meldungMitOrt } from './studio-meldung.js';
import { erstelleTagebuch } from './seq-tagebuch.js';
import { AGENT, erstelleAgentMeldung, erstelleNachlesen, fremderSatz } from './seq-nachlesen.js';
import { PAKET_SATZ, seiteVeraltet } from './paket-hinweis.js';
import { bahnenImMuster, eigenerKlang } from './geraet-musterklang.js';
import { bpmVon, eigenesTempo, eingabeSatz, kettenTempoSatz, mitEigenemTempo, tempoGilt, tempoStellen, tempoText, tempoZiel, traegtTempi } from './muster-tempo.js';
import { erstelleMusterKlangMenue } from './seq-musterklang-menue.js';

/** So antwortet eine Engine, die ein Feld des Befehls nicht kennt (`server/ws.rs`, Parsefehler mit `id`). */
const BEFEHL_UNLESBAR = 'Die Nachricht ist kein gültiger Befehl';
/** So lange ruht die Hand, bis eine Musterwahl in die Datei geht; Ton und Bild warten darauf nie. */
const WAHL_SICHERN_MS = 350;

const LIVE_VORLAUF_MS = 115;

/**
 * Wie lange das Studio auf die Quittung einer Aktivierung wartet. Die Engine klopft bei voller Klassenwarteschlange
 * bis zu 1 200 × 25 ms = 30 s an (`ZEITLINIE_KAPAZITAETSRETRIES`, `server/ws.rs`), und das Klangladen wartet bis zu 2
 * s auf den Planungsdienst (`server/seq_klangladen.rs`). Die Frist liegt darum über der längsten Dauer der Engine.
 */
const AKTIVIERUNG_FRIST_MS = 35000;

/**
 * Die Autosicherung des Klangs: 0,5 s nach einer Änderung. Läuft dann gerade etwas anderes (ein Auftrag, eine
 * Geste, ein Entwurf, keine Engine), plant sie sich mit doppelter Wartezeit neu, höchstens 4 s.
 */
const KLANG_WARTEN_MS = 500, KLANG_WARTEN_HOECHSTENS_MS = 4000;

/** Klang, Noten und Laufzustand haben getrennte Quittungen. Ein gespeicherter
 * Griff bleibt gespeichert, wenn danach die Live-Verbindung ausfällt. */
export function ruesteSeqProjektEditor({karte, host, schrittrasterHost, musterleiste, drop = null, token, sitzung, neueId, senden,
  adresse, stimme, waehleStimme, oeffnePianoRoll, vorhoeren, istOffen, abschnittHost = null, laufAnzeige = null, quellziel = null, quellfehler = null, jetzt = () => performance.now(),
  mitlaufen = () => true, geraeteRack = null, neueSpur = null, nachKopie = null, rasterSchritt = s => s?.schritt, wechselTakte = () => 0, klangSuchen = () => {}, geraetZeigen = () => {}, fahrtZeigen = () => {}, kurzmeldung = () => null, neuesBild = () => {}, dockFolgen = () => {}}) {
  const el = (tag, klasse, text='') => Object.assign(document.createElement(tag), {className:klasse,textContent:text});
  const projektband=el('div','seq-projektband');
  const liste=el('select',''); liste.setAttribute('aria-label','Sequenzerprojekt');
  const laden=el('button','knopf knopf-still knopf-schmal','Öffnen'); laden.type='button';
  // Gesucht und geöffnet wird in der Projektwahl. Feld und Taste bleiben ihr Werk dahinter: Sie halten den gewählten
  // Namen und tragen Sperre und Auftrag.
  liste.hidden=laden.hidden=true;
  // Die mitgelieferten Stücke: Ein Griff legt eine eigene Kopie an und öffnet sie wie jedes andere Stück.
  const startgruppe=erstelleStartgruppe({oeffnen:s=>starte(async()=>{
    zeigeStand(`„${s.titel}“ wird bereitgelegt …`);
    const {name}=await startweg(s); await oeffnen(name,'global'); await listeHolen();
  },{entwurfVerwerfen:true,dokumentWechsel:true})});
  const startweg=erstelleStartweg({token,namen:async()=>{ await listeHolen(); return [...liste.options].map(o=>o.value); }});
  const startstuecke=liesVerzeichnis().then(s=>{ startgruppe.setze(s); return s.length; });
  const projektwahl=erstelleProjektwahl({start:startgruppe,oeffnen:name=>{liste.value=name;laden.click();},lesen:()=>listeHolen().catch(e=>zeigeStand(e.message))});
  const neuZeile=el('label','seq-neu-zeile'),neuName=el('input','seq-neu-name');
  neuName.type='text'; neuName.maxLength=64; neuName.autocomplete='off'; neuName.spellcheck=false; neuName.placeholder='Name (darf leer bleiben)';
  neuZeile.append(el('span','','Neues Stück'),neuName);
  const neu=el('button','knopf knopf-still knopf-schmal','Leer neu'); neu.type='button';
  neu.title='Leer neu: acht leere Muster, vier einfache Klänge, 120 BPM.';
  const projektkopie=el('button','knopf knopf-still knopf-schmal seq-projektkopie','Kopie'); projektkopie.type='button';
  projektkopie.title='Kopie: das geöffnete Projekt mit allen Mustern, Klängen und der Kette unter neuem Namen.';
  const neuKlang=el('button','knopf knopf-still knopf-schmal seq-neu-klang','Neu mit Klang'); neuKlang.type='button';
  neuKlang.title='Neu mit Klang: Geräte, Klänge, Mischung und Tempo bleiben, alle Muster sind leer. Dieses Stück bleibt, wie es ist.';
  const kickBass=el('button','knopf knopf-still knopf-schmal seq-neu-kickbass','Kick und Bass'); kickBass.type='button';
  kickBass.title='Kick und Bass: ein neues Stück mit gerader Kick und federndem Bass, spielt sofort und so laut wie ein fertiger Titel, acht Takte, 142 BPM. Dieses Stück bleibt, wie es ist.';
  const erneut=el('button','knopf knopf-still knopf-schmal','Neu laden'); erneut.type='button';
  erneut.title='Neu laden: den gesicherten Stand von der Platte holen, Entwurf verwerfen';
  const meldung=el('span','seq-projektstand','Notenprojekt wird beim Öffnen bereitgestellt.'); meldung.setAttribute('role','status');
  // Läuft ein Beat des alten Rasters (Pult oder MCP), ist dies der Griff, der nur
  // ihn anhält.
  const rasterStopp=el('button','knopf knopf-schmal seq-raster-stopp','Raster-Beat anhalten'); rasterStopp.type='button';
  rasterStopp.hidden=true;
  projektband.append(projektwahl.element,liste,laden,neuZeile,neu,erneut,meldung,rasterStopp,kickBass,neuKlang,projektkopie); musterleiste.before(projektband);
  const versionSichern=el('button','knopf knopf-still knopf-schmal','Version sichern');versionSichern.type='button';projektband.append(versionSichern);
  // „Varianten“ steht neben „Version sichern“ in der ersten Zeile.
  const variantenplatz=el('span','seq-variantenplatz');projektband.append(variantenplatz);
  const kontextAnzeige=el('span','seq-kontextanzeige');kontextAnzeige.setAttribute('role','status');projektband.append(kontextAnzeige);
  const kontextHinweis=el('span','seq-kontexthinweis');kontextHinweis.hidden=true;
  const kontextHinweisText=el('span','seq-kontexthinweis-text');kontextHinweis.append(kontextHinweisText);projektband.append(kontextHinweis);
  const laengenlabel=el('label','seq-musterlaenge','Takte '), laenge=el('input','');
  const transport=karte.querySelector('#seq-start');
  // Start/Stopp in der Grammatik des Pults: `spiel` im Stand, `halt` im Lauf aus `symbole.js`, das Wort daneben. Ohne
  // SVG-Dokument (Modellproben) bleibt der Knopf ein Wort.
  const transportSymbol=!!transport && typeof globalThis.document?.createElementNS==='function';
  const transportWort=transportSymbol?el('span','seq-start-wort'):transport, transportBild=el('span','seq-start-bild');
  let transportBildName='';
  if (transportSymbol) {
    transportBild.setAttribute('aria-hidden','true'); transportWort.textContent=transport.textContent.trim()||'Start';
    transport.replaceChildren(transportBild,transportWort);
  }
  // Heißt die Taste „Weiter ab Takt 40“, steht der gewohnte Start daneben, mit einem Griff.
  const vonVorn=el('button','knopf knopf-still seq-von-vorn'), vonVornWort=el('span','','Von vorn');
  vonVorn.type='button'; vonVorn.hidden=true; vonVorn.append(symbol('anfang',16),vonVornWort); transport?.after?.(vonVorn);
  laenge.type='number'; laenge.min='1'; laenge.step='1'; laenge.value='1';
  laenge.setAttribute('aria-label','Länge des gewählten Musters in Takten'); laengenlabel.append(laenge); musterleiste.append(laengenlabel);
  // Eine Klappe „Muster-Werkzeuge“ für Kopiermodus, Klangbindung und
  // Variantenwerkzeuge, Musterbank und Verlauf, Notenauswahl und Konfliktfeld,
  // „Ansicht ab Takt“, drei Freeze-Knöpfe und „Musteraktionen“: Dauerhaft in der
  // Leiste nähmen sie bei 1366 × 768 zu viel Höhe.
  const werkzeugklappe=el('details','seq-musterwerkzeuge-klappe');
  const werkzeuggriff=el('summary','seq-musterwerkzeuge-griff');
  const griffzustand=el('span','seq-musterwerkzeuge-zustand');
  werkzeuggriff.append(el('span','seq-musterwerkzeuge-wort','Muster-Werkzeuge'),griffzustand);
  const werkzeugflaeche=el('div','seq-musterwerkzeuge-flaeche');
  werkzeugklappe.append(werkzeuggriff,werkzeugflaeche);
  // Eine Überlage wie „Fassungen“. Escape, ein Klick daneben und der Fokus anderswo schließen sie.
  const flach=()=>werkzeugklappe.dataset?.flach==='ja';
  const werkzeugZu=(zumGriff=false)=>{ if(!werkzeugklappe.open||flach())return; werkzeugklappe.open=false; if(zumGriff)werkzeuggriff.focus(); };
  globalThis.document?.addEventListener?.('pointerdown',e=>{ if(werkzeugklappe.open&&!werkzeugklappe.contains(e.target))werkzeugZu(); },true);
  werkzeugklappe.addEventListener('keydown',e=>{ if(e.key!=='Escape'||!werkzeugklappe.open||flach())return; e.preventDefault();e.stopPropagation();werkzeugZu(true); });
  werkzeugklappe.addEventListener('focusout',e=>{ if(werkzeugklappe.open&&e.relatedTarget&&!werkzeugklappe.contains(e.relatedTarget))werkzeugZu(); });
  // Die Lage wird beim Öffnen und bei jeder Fenstergröße neu gerechnet.
  function werkzeugLage() {
    if(!werkzeugklappe.open||flach()||typeof werkzeugflaeche.getBoundingClientRect!=='function'||!werkzeugflaeche.style)return;
    werkzeugflaeche.style.left='0px';
    const r=werkzeugflaeche.getBoundingClientRect(), rand=8, ueber=r.right-((globalThis.innerWidth||r.right)-rand);
    if(ueber>0) werkzeugflaeche.style.left=`${-Math.min(ueber,Math.max(0,r.left-rand))}px`;
    else if(r.left<rand) werkzeugflaeche.style.left=`${rand-r.left}px`;
  }
  werkzeugklappe.addEventListener('toggle',werkzeugLage);
  globalThis.addEventListener?.('resize',werkzeugLage);
  /** Wie viele Taten aus der Klappe gerade laufen (für den Griff). */
  let werkzeugLaeuft=0;
  let belegungStand='';
  const werkzeugTat=auftrag=>{
    werkzeugLaeuft++; zeichneSteuerung();
    return Promise.resolve(auftrag).finally(()=>{ werkzeugLaeuft--; zeichneSteuerung(); });
  };
  const sichtLabel=el('label','seq-musterlaenge','Ansicht ab Takt '), sichtTakt=el('input','');
  sichtTakt.type='number';sichtTakt.min='1';sichtTakt.step='1';sichtTakt.value='1';
  sichtTakt.setAttribute('aria-label','Notenansicht ab Takt, acht Takte im Sichtfenster');
  sichtLabel.append(sichtTakt);werkzeugflaeche.append(sichtLabel);
  const quellstand=el('span','seq-quellstand',quellfehler??'');quellstand.setAttribute('role','status');quellstand.hidden=!quellziel&&!quellfehler;
  projektband.append(quellstand);
  let quelleVersucht=false;
  let quelleLaufzeit=false;
  const aktionen=el('div','seq-musteraktionen');
  const kopieren=el('button','knopf knopf-still knopf-schmal','Noten kopieren'); kopieren.type='button';
  const kopierziel=el('select',''); kopierziel.setAttribute('aria-label','Ziel der Kopie: nur freie Muster');kopierziel.title='Wohin die Kopie geht – nur freie Muster';
  const kopiermodus=el('select','');kopiermodus.setAttribute('aria-label','Umfang der Musterkopie');
  for(const [wert,text] of [['vollstaendig','Vollständig'],['nurNoten','Nur Noten']]) {
    const option=el('option','',text);option.value=wert;kopiermodus.append(option);
  }
  kopiermodus.value='vollstaendig';
  const kopierhilfe=el('span','seq-kopierhilfe');kopierhilfe.id='seq-kopierhilfe';
  kopiermodus.setAttribute('aria-describedby',kopierhilfe.id);
  const kopierhinweis=()=>{kopierhilfe.textContent=kopiermodus.value==='vollstaendig'
    ?'Kopie: Noten, Länge, Groove, Fahrten, Klangbindung und eigener Klang.'
    :'Nur Noten und Länge; Zielgroove, Zielautomation und Zielklang bleiben erhalten.';kopiermodus.title=kopierhilfe.textContent;};
  kopierhinweis();kopiermodus.addEventListener('change',kopierhinweis);
  // Kurz „→ 2“: Das Ziel steht im selben Rahmen wie das Kopiesymbol, der Pfeil sagt „nach“.
  for (let nr=0;nr<8;nr++) { const o=el('option','',`→ ${nr+1}`); o.value=String(nr); o.setAttribute('aria-label',`Muster ${nr+1}`); kopierziel.append(o); }
  // Eine Kopie überschreibt nichts: Das Ziel ist der nächste freie Platz hinter dem bearbeiteten Muster. Eine Wahl von
  // Hand gilt, solange ihr Platz frei ist.
  const keinZiel=el('option','','voll');keinZiel.value='';keinZiel.hidden=true;kopierziel.append(keinZiel);
  let zielVonHand=null;
  function zieleSetzen() {
    const s=client.roh(); if (!s) return;
    const frei=seqFreiePlaetze(s.projekt,s.adresse,platz,kopiermodus.value);
    for (const o of kopierziel.options) if (o!==keinZiel) o.disabled=!frei.includes(Number(o.value));
    if (!frei.includes(zielVonHand)) zielVonHand=null;
    keinZiel.hidden=frei.length>0;
    kopierziel.value=frei.length?String(zielVonHand??frei[0]):'';
    kopieren.setAttribute('aria-label',frei.length?`Muster ${platz+1} nach ${Number(kopierziel.value)+1} kopieren`:'Kopieren: kein freies Muster');
  }
  kopierziel.addEventListener('change',()=>{zielVonHand=Number(kopierziel.value);zieleSetzen();});
  kopiermodus.addEventListener('change',zieleSetzen);
  const leeren=el('button','knopf knopf-still knopf-schmal','Leeren'); leeren.type='button';
  leeren.setAttribute('aria-label','Alle Noten des gewählten Musters entfernen');
  leeren.title='Alle Stimmen dieses Musters leeren. Rückgängig stellt sie wieder her.';
  const verdoppeln=el('button','knopf knopf-still knopf-schmal','Wiederholen ×2'); verdoppeln.type='button';
  const musterschutz=el('button','knopf knopf-still knopf-schmal','Muster schützen');musterschutz.type='button';
  const fassungsschutz=el('button','knopf knopf-still knopf-schmal','Fassung schützen');fassungsschutz.type='button';
  /** Schloss und Name; was der Klick tut, steht im `aria-label`. Ohne SVG-fähiges Dokument bleibt der ganze Satz. */
  function schutzWort(knopf,name,an) {
    const satz=an?`${name} geschützt · Freigeben`:`${name} schützen`;
    if (typeof symbol!=='function' || typeof globalThis.document?.createElementNS!=='function') { knopf.textContent=satz; return; }
    if (knopf.dataset.satz===satz) return;
    knopf.dataset.satz=satz; knopf.setAttribute('aria-label',satz);
    knopf.replaceChildren(symbol('schloss',16),el('span','',name));
  }
  musterschutz.title=fassungsschutz.title='Änderungen werden als neue Variante gespeichert; die geschützte Referenz bleibt erhalten.';
  // Kopie als ein Baustein (Symbol und Ziel in einem Rahmen), daneben ×2; das Leeren steht abgesetzt am rechten
  // Ende. Die Reihenfolge im Dokument bleibt (Kopie, Ziel, Leeren, ×2 — Modellproben und Rückwege lesen sie so); die
  // sichtbare stellt `order` im Stylesheet.
  const aktionentrenner=el('span','seq-musteraktionen-trenner');aktionentrenner.setAttribute('aria-hidden','true');
  kopieren.className+=' seq-kopie-knopf';kopierziel.className+=' seq-kopie-ziel';
  leeren.className+=' seq-leeren-knopf';verdoppeln.className+=' seq-doppeln-knopf';
  aktionen.append(kopieren,kopierziel,leeren,verdoppeln,aktionentrenner); musterleiste.append(aktionen);
  // Der Umfang der Kopie gilt für den Knopf oben; gewählt wird er hier.
  const kopiermodusfeld=el('label','seq-musterlaenge','Kopie ');kopiermodusfeld.append(kopiermodus);
  const werkzeugreihe=el('div','seq-werkzeugreihe');
  // Der Schutz bleibt ohne Klappe sichtbar: ★ am Musterplatz und „geschützt“ in seinem Namen.
  werkzeugreihe.append(kopiermodusfeld,musterschutz,fassungsschutz);
  werkzeugflaeche.append(werkzeugreihe);
  const freezeButtons = ['Spur einfrieren','Muster einfrieren','Auftauen'].map((text, i) => {
    const k=el('button','knopf knopf-still knopf-schmal',text); k.type='button';
    k.dataset.seqFreeze=String(i); k.setAttribute('aria-label',text);
    k.addEventListener('click',()=>{
      if (!musterBedienbar()) return;
      const nr=platz, track=i===0?sichtSpur:null;
      if(i===0&&!track) {zeigeStand('Zuerst eine Stimme wählen.','error');return;}
      // Der Knopf sperrt sich während der Tat; den Fokus hält solange die Klappe statt
      // <body>, danach geht er an den Knopf zurück.
      const zurueck=fokusParken(k,werkzeugflaeche);
      void werkzeugTat(starte(async()=>{
        await klangSichern();
        await sichern(()=>client.freeze(nr,i===2?'auftauen':'einfrieren',track));
        await liveAktivieren(true);
      })).finally(zurueck);
    });
    werkzeugreihe.append(k); return k;
  });
  const klangbindung=el('span','seq-klangbindung'),abzweigen=el('button','knopf knopf-still knopf-schmal seq-klang-eigen','Eigener Klang');
  abzweigen.setAttribute('aria-label','Klang für diese Variante abzweigen');
  abzweigen.title='Dieses Muster bekommt eine Kopie seines Klangs. Die anderen Muster bleiben, wie sie sind.';
  abzweigen.type='button';klangbindung.id='seq-klangbindung';abzweigen.setAttribute('aria-describedby',klangbindung.id);
  const variantenwerkzeuge=el('details','seq-variantenwerkzeuge');
  const musterwertung=el('select','');musterwertung.setAttribute('aria-label','Bewertung dieses Musters');
  for(let i=0;i<=5;i++){const option=el('option','',i?`${i} / 5`:'Unbewertet');option.value=String(i);musterwertung.append(option);}
  const musterwerten=el('button','knopf knopf-still knopf-schmal','Muster bewerten');musterwerten.type='button';
  musterwertung.className='seq-musterwertung';musterwerten.className+=' seq-musterwerten';
  // Varianten, Bank, Verlauf und Auswahl sind ein Register: höchstens eines ist offen (`name`).
  variantenwerkzeuge.name='seq-muster-register';
  variantenwerkzeuge.append(el('summary','','Varianten'),klangbindung,kopierhilfe,abzweigen,musterwertung,musterwerten);
  werkzeugflaeche.append(variantenwerkzeuge);
  const kettenfeld=el('details','seq-ketteneditor seq-kettenfeld'),kettenliste=el('div','seq-kettenglieder');
  const kettenan=el('input','');kettenan.type='checkbox';kettenan.id='seq-kette-aktiv';
  const kettenwahl=el('label','seq-kettenwahl');kettenwahl.append(kettenan,el('span','','Kette'));kettenan.setAttribute('aria-label','Kette spielen');
  const kettendazu=el('button','knopf knopf-schmal seq-kette-dazu','Muster hinzufügen');kettendazu.type='button';
  const kettenhilfe=el('span','seq-kettenhilfe','Kette voll (16) – zuerst ein Glied entfernen.');
  kettenhilfe.id='seq-kette-sperrgrund';kettenhilfe.hidden=true;kettenhilfe.setAttribute('role','status');
  // Die Musterkette steht als erste Gruppe in der Klappe „Muster-Werkzeuge“. Spielt die Kette, sagt es der Griff
  // der Klappe auch zugeklappt („· Kette an“, `zeichneSteuerung`).
  kettenfeld.append(el('summary','','Musterkette'),kettenwahl,kettenliste,kettendazu,kettenhilfe);sichtLabel.before(kettenfeld);
  const aufnahmefeld=el('div','seq-musteraufnahme'),aufnahmeknopf=el('button','knopf knopf-schmal','Aufnehmen');
  aufnahmeknopf.type='button';
  const aufnahmeraster=el('select','');aufnahmeraster.setAttribute('aria-label','Raster der Studioaufnahme');
  for (const wert of ['1/16','1/8']) {const o=el('option','',wert);o.value=wert;aufnahmeraster.append(o);}
  aufnahmeraster.value='1/16';
  const aufnahmesichern=el('button','knopf knopf-schmal','Aufnahme sichern'),aufnahmeweg=el('button','knopf knopf-still knopf-schmal','Verwerfen');
  aufnahmesichern.type=aufnahmeweg.type='button';
  const aufnahmestand=el('span','seq-aufnahme-stand','Muster starten, dann Klaviatur aufnehmen.');aufnahmestand.setAttribute('role','status');
  aufnahmestand.id='seq-studio-aufnahme-stand';
  aufnahmefeld.append(aufnahmeknopf,aufnahmeraster,aufnahmesichern,aufnahmeweg,aufnahmestand);musterleiste.append(aufnahmefeld);
  musterleiste.append(werkzeugklappe);
  // Der Sperrgrund am Ort: eine Zeile unter den Musterknöpfen, nur solange eine
  // Sperre gilt — der Satz und bis zu zwei Griffe, die sie ohne Neustart der Engine
  // aufheben. Die gesperrten Knöpfe des Musterbereichs verweisen mit
  // aria-describedby auf den Satz.
  const SPERRGRUND_ID='seq-sperre-grund';
  const sperrzeile=el('div','seq-sperre'),sperrgrund=el('span','seq-sperre-grund');
  sperrgrund.id=SPERRGRUND_ID; sperrgrund.setAttribute('role','status');
  const sperrwege=['knopf knopf-schmal seq-sperre-weg','knopf knopf-still knopf-schmal seq-sperre-weg'].map(klasse=>{
    const k=el('button',klasse); k.type='button'; k.hidden=true; return k;
  });
  sperrzeile.hidden=true; sperrzeile.append(sperrgrund,...sperrwege); musterleiste.append(sperrzeile);
  let kettenglieder=[],kettenFelder=[],kettenGebaut=null;
  let ort=null, platz=0, beschaeftigt=false, bedienbar=false, engineBereit=false, bereit=false, autoZiel=null;
  // `tempo`: eine Tempoeingabe, die noch nicht gesichert ist, `{bpm, muster}`; `muster` ist `null`, wenn sie dem Grundtempo gilt.
  let klangVersion=0, klangGesichert=0, tempo=null, timer=null, listenAnfrage=0;
  /** Spuren (ab 0), auf denen „Klänge“ gerade einen Klang probt: Ihr Klang gehört nicht ins Projekt. */
  let aufProbe=[];
  let spielend=false, fremd=null, dokumentWechselt=false, gebunden=null, musterStand=null, liveProjekt=null;
  // Was klingt und wo: eine Stelle, ein Stand je Adresse. `spielend`, `liveProjekt` und `laufBindung` gehören der
  // Auftragslogik (Start, Tausch, Aufnahme); was man sieht, entscheidet allein die Live-Anzeige.
  const liveAnzeige=erstelleLiveAnzeige();
  let sichert=false, liveWartet=false, statusFehler=null, statusTat=null;
  let rendert=false;
  let warSichtbar=null;
  // Die Teile der Karte, die die Steuerung in jedem Bild anfasst, einmal gesucht: Die Suche über die ganze Karte ist
  // je Bild zu teuer. Neu gesucht wird, wenn das Studio sichtbar wird oder ein gemerkter Teil die Karte verlassen
  // hat; die acht Musterknöpfe baut index.js einmal und ändert nur ihren Zustand.
  let teileMerk=null, plaetzeMerk=null;
  const drin=(wurzel,k)=>typeof wurzel.contains==='function' && wurzel.contains(k);
  // Kettenleiste: Die Kette steht als Blöcke in der Reiterzeile an der Stelle des Laufbands — immer sichtbar,
  // Kachel hineinziehen = Glied, Kante ziehen = Wiederholungen. Die Klappe „Musterkette“ bleibt an Ort und Stelle als
  // unsichtbare Quelle: `binden` baut ihre Zeilen, die Proben und die Ansicht `kette-leiste` bedienen sie.
  kettenfeld.hidden=true;
  const kettenleisteWirt=el('div','seq-kettenleiste');
  /** Für welchen Stand die Leiste zuletzt Daten bekam (`zeichneSteuerung`), und ein Startpunkt, der auf die Bindung
   * seines Musters wartet (Klick auf einen Block, `kopfZeichnen`). */
  let kettenleisteStand='', startWunsch=null;
  const kettenleiste=typeof ruesteKettenleiste==='function' ? ruesteKettenleiste(kettenleisteWirt,{
    kacheln:()=>platzknoepfe(),
    schreiben:(glieder,an)=>ketteSchreiben(glieder,an),
    waehle:nr=>{ void (kettenan.checked ? waehleInKette(nr) : waehlePlatz(nr)).catch(()=>{}); },
    startpunkt:(schritt,nr=platz)=>{
      if (schritt===null) { startWunsch=null; startpunktSetzen(null); return; }
      startWunsch={nr,schritt,bis:jetzt()+4000};
    },
    belegt:()=>(musterStand?.muster??[]).flatMap((m,nr)=>m.noten>0&&nr<8?[nr]:[]),melde:satz=>zeigeStand(satz),
    bedienbar:()=>musterBedienbar()}) : null;
  /**
   * Klick auf einen Block der eingeschalteten Kette: sein Muster bearbeiten, ohne die Kette anzufassen — wie die
   * Musterwahl bei laufender Kette. Die Kachel schaltet im Stillstand die Kette ab und spielt ihr Muster. Ohne Kette
   * gilt `waehlePlatz`.
   */
  const waehleInKette=nr=>waehlePlatz(nr,true);
  /**
   * Das 16-Punkt-Bild eines Musters: je Schritt des ersten Takts, ob dort eine Note beginnt — für die Musterkacheln
   * und die Blöcke der Kettenleiste dieselbe Rechnung.
   */
  const punktbildVon=(muster,ppq)=>{
    const an=new Array(16).fill(false);
    for(const n of muster?.notes??[]){
      const s=Math.floor(((n.start?.tick??0)+(n.start?.subTick??0)/4294967296)*4/ppq);
      if(s>=0&&s<16)an[s]=true;
    }
    return an;
  };
  if (kettenleiste) {
    const laufband=karte.querySelector?.('.seq-laufband');
    if (laufband) laufband.before(kettenleisteWirt);
    else if (typeof musterleiste.after==='function') musterleiste.after(kettenleisteWirt);
  }
  function kartenteile() {
    if (!teileMerk || !teileMerk.alle.length || teileMerk.alle.some(t=>!drin(karte,t))) {
      teileMerk={alle:[...karte.querySelectorAll('#seq-dock-klaenge,.seq-spuren,.seq-werkleiste,.seq-stimmenzahl,.seq-fx-tafel,.seq-rampe-zeile,.seq-sendpult')],
        stimmenband:karte.querySelector('.seq-stimmenzahl')};
    }
    return teileMerk;
  }
  function platzknoepfe() {
    if (!plaetzeMerk || !plaetzeMerk.length || plaetzeMerk.some(k=>!drin(musterleiste,k))) plaetzeMerk=[...musterleiste.querySelectorAll('[data-platz]')];
    return plaetzeMerk;
  }
  // ── Bedienung hängt nie
  // Ein scheiterndes Klangsichern hält keinen Griff auf: Musterwechsel, Länge, Kette, Freeze und Start laufen
  // weiter, und der Fehler steht als eigene Zeile unter den Mustern, mit Satz und einem Griff, bis er behoben ist.
  // Ebenso ein Aktivierungsfehler.
  let klangFehler=null, aktivFehler=null;
  /** Am Gesicherten ändert es nichts. */
  let klageSatz='', klageZeit=0;
  // Ebenso ein Effektwert, dessen Endbefehl erst nach dem Sichern scheitert (`effektTat`). Der Wert ist die Adresse,
  // deren Klang offen ist (Geräte: `global`), sonst null: Nachgeholt wird nur an derselben Adresse.
  let klangLadenOffen=null;
  const stimmenLive=erstelleStimmenLive({sende:b=>sendeBefehl({...b,id:neueId()})});
  /** Für welches Stück und welche Spuren diese Seite zuletzt den ganzen Klang geladen hat. */
  let klangDa='';
  const klangMarke=()=>{ const s=client.roh(); return `${s?.adresse}|${s?.name}|${s?.projekt.globalSequencer?.trackIds}`; };
  // Der eigene Stopp läuft gerade (ein zweiter Klick tut nichts).
  let stopptGerade=false;
  // ── Meldeband
  // ein Ort für Fehler und Hinweise des Studios: eine eigene Zeile über der Naht des Docks, die der Arbeitsplatz dorthin stellt. Sie verdeckt
  // keinen Regler, und oben bewegt sich nichts.
  const zustandszeile=el('div','seq-meldeband seq-klangzustand'),zustandszeichen=el('span','seq-meldeband-zeichen'),
    zustandssatz=el('span','seq-klangzustand-satz'),
    zustandstat=el('button','knopf knopf-schmal seq-klangzustand-tat'),
    zustandspur=el('button','knopf knopf-schmal seq-meldeband-spur');
  zustandstat.type='button'; zustandspur.type='button'; zustandspur.hidden=true;
  zustandssatz.setAttribute('role','status'); zustandszeile.hidden=true; zustandszeichen.setAttribute('aria-hidden','true');
  zustandszeile.tabIndex=-1;
  if (typeof globalThis.document?.createElementNS==='function') zustandszeichen.append(symbol('warnung',16),symbol('haken',16));
  zustandszeile.append(zustandszeichen,zustandssatz,zustandstat,zustandspur);
  const meldeAnker=el('div','seq-meldeband-anker'); meldeAnker.append(zustandszeile);
  {
    // Ohne Studio steht das Band hinter der Musterleiste.
    const huelle=karte.querySelector?.('#seq-klaviatur-huelle');
    if (huelle && typeof huelle.before==='function') huelle.before(meldeAnker); else musterleiste.append(meldeAnker);
  }
  /**
   * `klangHerkunft`: Die Engine trägt den Klang eines anderen Projekts. Erneut sichern hilft dann nicht; der Griff
   * lädt den Klang aus der Datei.
   */
  function klangFehlerSetzen(e) {
    // Der Zeitgeber versucht es erst nach einer neuen Änderung wieder (`planKlangSichern`); sonst holte ein dauerhafter
    // Fehler alle 500 ms den Spiegel und aktivierte im Stand den Plan. Klartext ohne Präfix der Engine: „Klang nicht
    // gesichert — Spur 7: …“.
    klangFehler={satz:`Klang nicht gesichert — ${klartext(e?.message??e)}`,tat:e?.code==='klangHerkunft'?'klangLaden':'erneut',version:klangVersion};
    insProtokoll(String(e?.message??e),klangFehler.satz);
  }
  const ZUSTANDSTATEN={erneut:'Erneut',verstanden:'Verstanden',klangLaden:'Klang aus Datei laden',aktivieren:'Erneut',neuLaden:'Neu laden',seiteNeu:'Neu laden',zurueckholen:'Zurückholen'};
  const papierkorb=erstellePapierkorbWeg({token});
  /** Klartext statt Kennungen: Spur, Muster und Regler heißen in jeder Meldung wie auf dem Schirm. */
  let namenMerk=null;
  function namenJetzt() {
    const s=client.roh(); if (!s) return null;
    const katalog=geraeteRack?.katalog?.()??null;
    if (namenMerk?.projekt!==s.projekt || namenMerk.katalog!==katalog || namenMerk.ort!==(s.adresse??ort)) {
      const projekt=s.projekt; let namen=null;
      try { namen=studioNamen({projekt,besitzer:seqBesitzer(projekt,s.adresse??ort),katalog,name:seqSchrittName}); } catch { /* ohne Stand bleibt der Satz */ }
      namenMerk={projekt,katalog,ort:s.adresse??ort,namen};
    }
    return namenMerk.namen;
  }
  const klartext=t=>meldungKlartext(t,namenJetzt());
  /** Die Meldung im Wortlaut der Engine steht in der Konsole, einmal je Meldung. */
  let rohMerk='';
  function insProtokoll(roh,satz) {
    if (!roh || roh===satz || roh===rohMerk) return;
    rohMerk=roh; globalThis.console?.warn?.(`Studio: ${roh}`);
  }
  const RASTER_BAND='Im Pult läuft ein Raster-Beat weiter — Start spielt stattdessen dieses Projekt';
  const STILL_ARTEN=new Set(['unbekannterKlang','quelle']);
  const agentMeldung=erstelleAgentMeldung({jetzt,verlauf:()=>client.roh()?.verlauf,imBlick:()=>globalThis.document?.hasFocus?.()??true});
  /** Was das Band sagt: zuerst eine Aufnahme, der gerade etwas fehlt, dann ein Fehler (Klang, Wiedergabe, Auftrag), sonst ein Hinweis (Raster-Beat, die
   * Klanghinweise der gewählten Spur), sonst nichts. `wort` steht am festen Platz der Reiterzeile. */
  function meldebandInhalt() {
    // Läuft gerade eine Aufnahme leer, geht das allem vor: Sie lässt sich jetzt retten, ein Fehler am Klang steht danach auch noch da.
    const kurz=kurzmeldung();
    if (kurz?.druck) return {art:'aufnahme',stufe:'hinweis',wort:'Aufnahme',satz:kurz.satz,tat:kurz.taste&&'aufnahme',taste:kurz.taste,eigeneSpur:true};
    const da=meldungDesStudios(); if (da?.stufe==='fehler') return da;
    // Was der Agent eben getan hat: In der Naht wäre der Satz nach „Agent: Bass …“ zu Ende.
    const agent=agentMeldung.satz(); if (agent) return {art:'kurz',stufe:'hinweis',wort:'Agent',satz:agent,tat:null,eigeneSpur:true};
    if (da) return da;
    if (kurz) return {art:'kurz',stufe:'hinweis',wort:'Aufnahme',satz:kurz.satz,tat:null,eigeneSpur:true};
    return seiteVeraltet()?{art:'paket',stufe:'hinweis',wort:'Neuere App',satz:PAKET_SATZ,tat:'seiteNeu'}:null;
  }
  function meldungDesStudios() {
    const weg=papierkorb.satz(client.standInfo()?.name);
    if (weg) return {art:'geloescht',stufe:'fehler',wort:'Gelöscht',satz:weg,tat:'zurueckholen'};
    if (klangFehler) return {art:'klang',stufe:'fehler',wort:'Klang',satz:klangFehler.satz,tat:klangFehler.tat};
    if (aktivFehler) return {art:'aktivierung',stufe:'fehler',wort:'Wiedergabe',satz:aktivFehler.satz,tat:aktivFehler.tat};
    if (klageSatz) return {art:'klage',stufe:'fehler',wort:'Fehler',satz:klageSatz,tat:null};
    if (statusFehler==='error'||statusFehler==='conflict') {
      const satz=meldung.textContent;
      if (satz) return {art:'auftrag',stufe:'fehler',wort:statusFehler==='conflict'?'Konflikt':'Fehler',satz,
        tat:statusTat??(statusFehler==='conflict'||client.standInfo()?.nachladenNoetig?'neuLaden':null)};
    }
    if (client.aeltererStand()) return {art:'vorgaenger',stufe:'fehler',wort:'Ältere Datei',
      satz:'Die letzte Fassung dieser Datei ist beschädigt und bleibt daneben liegen. Geöffnet ist der Stand davor.',tat:'verstanden'};
    // Die Engine plante, trägt aber nicht den Klang dieses Projekts.
    const fehlt=seqKlangFehlt(klangHinweise().allgemein);
    if (fehlt) return {art:'klang',stufe:'fehler',wort:'Klang',satz:fehlt,tat:'klangLaden'};
    // Eine Spur schweigt, weil ihre Datei fehlt: sagen, gleich welche Spur gewählt ist. „Klang aus Datei laden“ holt sie,
    // sobald die Datei wieder da ist.
    const still=seqStilleSpuren(klangHinweise().jeSpur);
    if (still) return {art:'datei',stufe:'fehler',wort:'Datei fehlt',satz:still,tat:'klangLaden'};
    if (rasterBeat()) return {art:'raster',stufe:'hinweis',wort:'Raster',satz:RASTER_BAND,tat:null};
    // In der kleinen Fassung fehlt der Chor eines Startprojekts; er liegt im Klangpaket.
    const ohneBank=stilleBank();
    if (ohneBank) return {art:'bank',stufe:'hinweis',wort:'Klangbank',satz:ohneBank,tat:'klangLaden',taste:'Erneut'};
    if (!bereit) return null;
    try {
      // Der Rohstand, keine Kopie.
      const nr=stimme?.(), roh=client.roh();
      const spur=Number.isInteger(nr)&&roh ? seqBesitzer(roh.projekt,roh.adresse??ort)?.spuren?.[nr] : null;
      const liste=spur ? (klangHinweise().jeSpur.find(e=>e.trackId===spur.id)?.hinweise??[]).filter(h=>h&&h.art!=='stumm') : [];
      if (liste.length) return {art:'spur',stufe:liste.some(h=>STILL_ARTEN.has(h.art))?'fehler':'hinweis',wort:'Klang',
        satz:`Spur ${nr+1}: ${liste.map(h=>h.satz).join(' · ')}`,tat:null,eigeneSpur:true};
    } catch { /* ohne Stand kein Hinweis */ }
    return null;
  }
  let bandMarke='';
  function zeichneKlangzustand() {
    const f=meldebandInhalt();
    if (zustandszeile.hidden===!!f) zustandszeile.hidden=!f;
    // „Spur n zeigen“, wenn der Satz eine Spur nennt (nicht bei den Sätzen der gewählten Spur selbst).
    const spurNr=f&&!f.eigeneSpur ? Number(/\bSpur (\d+)/.exec(f.satz)?.[1]) : NaN;
    const marke=f?`${f.art}|${f.stufe}|${f.wort}|${f.satz}|${f.tat}|${spurNr}`:'';
    if (marke!==bandMarke) {
      bandMarke=marke;
      zustandszeile.dataset.art=f?.art??''; zustandszeile.dataset.stufe=f?.stufe??''; zustandszeile.dataset.wort=f?.wort??'';
      if (f) {
        if (zustandssatz.textContent!==f.satz) zustandssatz.textContent=f.satz;
        zustandssatz.title=f.satz; zustandszeile.setAttribute('aria-label',`${f.stufe==='fehler'?'Fehler':'Hinweis'}: ${f.satz}`);
        zustandstat.hidden=!f.tat;
        if (f.tat) {
          zustandstat.textContent=f.taste??ZUSTANDSTATEN[f.tat]??'Erneut'; zustandstat.dataset.tat=f.tat;
          if (f.tat==='aufnahme' && typeof globalThis.document?.createElementNS==='function') zustandstat.prepend(symbol('mikro',14));
        }
        zustandspur.hidden=!Number.isInteger(spurNr)||spurNr<1;
        if (!zustandspur.hidden) { zustandspur.textContent=`Spur ${spurNr} zeigen`; zustandspur.dataset.spur=String(spurNr-1); }
      }
    }
    // Die Seite neu laden geht immer; was sich noch sichern lässt, sichert der Druck zuerst (`seiteNeuLaden`).
    if (f?.tat) zustandstat.disabled=!['seiteNeu','aufnahme'].includes(f.tat)&&(!bedienbar||beschaeftigt);
  }
  zustandspur.addEventListener('click',()=>{
    const nr=Number(zustandspur.dataset.spur);
    if (!Number.isInteger(nr)) return;
    waehleStimme(nr);
    // Die gewählte Zeile ins Bild (im nächsten Bild, wenn das Rack sie gezeichnet hat).
    globalThis.requestAnimationFrame?.(()=>karte.querySelector?.('.seq-step-zeile[data-gewaehlt="true"]')?.scrollIntoView?.({block:'nearest'}));
  });
  zustandstat.addEventListener('click',()=>{
    const tat=zustandstat.dataset.tat;
    if (tat==='neuLaden') { erneut.click(); return; }
    if (tat==='seiteNeu') { void seiteNeuLaden(); return; }
    if (tat==='aufnahme') { void kurzmeldung()?.druck?.(zustandstat); return; }
    if (tat==='zurueckholen') { starte(zurueckholen); return; }
    if (tat==='verstanden') { client.aeltererGesehen(); zeichneKlangzustand(); planKlangSichern(); return; }
    if (tat==='klangLaden') {
      // Der Klang der Engine gehört nicht zu diesem Projekt: Die Datei gilt, die Reglerstellung der Engine fällt weg.
      starte(async()=>{ klangGesichert=klangVersion; klangFehler=null; await liveAktivieren(true); });
    } else if (tat==='aktivieren') starte(()=>liveAktivieren(true));
    else starte(()=>klangSichern());
  });
  /** Das gelöschte Stück kommt aus dem Papierkorb zurück; danach geht jeder Griff wieder in seine Datei. */
  async function zurueckholen() {
    const vorher=client.standInfo()?.name, name=await papierkorb.zurueck();
    if (!name) return;
    klangFehler=null;
    if (name===vorher) { await client.nachLesen(); await klangSichern(); }
    else { await listeHolen(); await oeffnen(name,zielAdresse()); }
    zeigeStand(`${name} · wieder da`,null);
  }
  /** Holt das Klangladen nach einer Gerätetat (oder einer späten Absage eines Effektwerts) nach, sobald nichts mehr
   * läuft (aus `arbeit` und aus jedem Bild). */
  function klangLadenNachholen() {
    if (klangLadenOffen!==ort || beschaeftigt || !bereit || !engineBereit || ort!==zielAdresse()) return;
    const z=rasterStand();
    if (z.geste || z.pending || z.entwurf || aufnahme.zustand().offen) return;
    // Bis der Halt auch im Status steht, gälte der alte Lauf als Raster-Beat, und das Laden entfiele.
    if (stimmenLive.wartet() && (spielend || rasterLaeuft)) return;
    klangLadenOffen=null;
    starte(async()=>{ await klangSichern(); await liveAktivieren(true); });
  }
  /** Folgt die Engine gerade diesem Projekt und spielt es? */
  const folgtHier=()=>spielend && folgt && !!liveProjekt && liveProjekt===client.standInfo()?.name;
  /** Im Lauf wechselt nur, was sich änderte, sonst kommt der ganze Klang. */
  function klangHolen(davor) {
    if (!(folgtHier() && stimmenLive.wechsle(davor,client.roh().projekt))) stimmenLive.vergiss();
    klangLadenOffen='global'; klangLadenNachholen();
  }
  /**
   * Hier läuft ein Stück, dessen Klang diese Seite nicht geladen hat (F5, ein zweites Fenster): Welche Spuren die Engine nur im Lauf
   * bekam, weiß niemand mehr. Also gilt jede als neu, und beim Halt kommt der ganze Klang.
   */
  function laufAufnehmen() {
    if (!bereit || ort!=='global' || !folgtHier() || (!stimmenLive.wartet() && klangDa===klangMarke())) return;
    if (stimmenLive.wartet()) stimmenLive.zieheNach(schreibweg.projekt()); else stimmenLive.nimmAuf(client.roh().projekt);
    klangLadenOffen='global';
  }
  /**
   * Stopp außerhalb jeder Auftragsreihe: nie hinter dem Klangsichern, nie hinter `beschaeftigt`, einem Entwurf oder einer Geste.
   * Gesichert wird danach über den Zeitgeber (`planKlangSichern`). Ohne `seq` gilt die gewählte Adresse: Der Knopf zeigt ihren Lauf,
   * auch während ihr Projekt noch geladen wird.
   */
  async function stoppSofort(seq=zielAdresse()) {
    if (stopptGerade) return;
    if (seq==='global') probehoeren.loslassen();
    stopptGerade=true; zeichneSteuerung();
    try {
      await seqTransportGriff({wahl:'stopp',stoppen:()=>stoppen(seq),nachher:planKlangSichern});
      if (seq!==zielAdresse()) return;
      gezeigtesGilt();
      zeigeStand(`${client.standInfo()?.name??'Projekt'} · angehalten`);
    } catch(e) { zeigeStand(`Stopp nicht bestätigt: ${e?.message??e} · noch einmal drücken`,'error'); }
    finally { stopptGerade=false; zeichneSteuerung(); }
  }
  let laengeGebunden='1';
  let laufAnker=null;
  const gezeigtesMuster=()=>{ try { return seqBesitzer(client.roh()?.projekt,ort).muster[platz]?.id??null; } catch { return null; } };
  /** Das Tempo dieses Musters, ohne Angabe des gezeigten. Eine eben getippte Zahl gilt schon, bevor sie gesichert ist. */
  function tempoVon(id=null) {
    const p=client.roh()?.projekt; id??=gezeigtesMuster();
    return tempo!==null && tempo.muster===tempoZiel(p,id) ? tempo.bpm : bpmVon(p,ort??zielAdresse(),id);
  }
  let engineGrund=null, sperrCode=null, sperrSeit=0, sperrVersuch=null;
  // Läuft an dieser Adresse das alte Raster (seqStart aus dem Pult oder über MCP), kennt die Zeitlinie davon nichts:
  // `spielend` bleibt false.
  let rasterLaeuft=false, uebernahmeOffen=false, klangVerloren=false;
  // Wer nach einem eigenen Stopp auf die erste Statusmeldung ohne Lauf wartet (`laufEndeImStatus`).
  const laufEndeWarter=new Set();
  // Der jüngste Sequenzerstatus der Editor-Adresse (für `sliceWunsch`).
  let klangStatus=null;
  let kanalNamen=[], kanalTonhoehen=[];
  let stemQuellKey=null, stemQuellSpuren=[];
  let sliceOffen=false;
  globalThis.addEventListener?.('storage',e=>{
    if (e.key===`hades-seq-slices-${zielAdresse()}` && e.newValue) sliceOffen=true;
  });
  globalThis.addEventListener?.('hades-seq-slices',e=>{
    if (e.detail?.adresse===zielAdresse()) sliceOffen=true;
  });
  // Ein Zug an einem Regler ist ein Griff.
  let reglerGriff=false;
  // Der laufende Auftrag als Versprechen, das nie scheitert: Wer nicht verloren gehen darf, wartet auf ihn.
  let laufenderAuftrag=null, wahlWunsch=null;
  // Welche Revision eine eigene Klangsicherung durch welche ersetzt hat. Sie ändert nur Klangwerte: Ein Effektfenster
  // oder ein Export auf dem Stand davor ist dadurch nicht überholt.
  const klangFolge=new Map();
  function klangNachfolger(von,bis) {
    for (let r=von,i=0;i<=klangFolge.size;i++) { if (r===bis) return true; if (!klangFolge.has(r)) return false; r=klangFolge.get(r); }
    return false;
  }
  const quittungen=new Map();
  // Je Adresse die letzte gültige Meldung `seqZeitlinie`: Ein Wechsel dorthin weiß damit, was läuft.
  const laufRevisionen=new Map(), laufMeldungen=new Map();
  const aufnahme=erstelleSeqFreieAufnahme();
  let aufnahmePunkt=null,aufnahmePunktZeit=null;
  let rasterAufnahmeAn=false;
  let laufBindung=null, rasterBindung=null;
  let sichtSpur=null, kontextFolge=0, kontextLetzter='', kontextZeit=-Infinity, kontextUnterwegs=false;
  let wiederverbinden=false, kontextPrueft=false, verbindungsFolge=0;
  const zwei = n => String(n).padStart(2,'0');
  const nameFuer = () => {
    const d=new Date();
    return `Sequenzer ${d.getFullYear()}-${zwei(d.getMonth()+1)}-${zwei(d.getDate())} ${zwei(d.getHours())}-${zwei(d.getMinutes())}-${zwei(d.getSeconds())}-${crypto.randomUUID().slice(0,4)}`;
  };
  const merker = seq => `hades-seq-projekt-${seq}`;
  const zielAdresse = () => seqAdresse(adresse()||'global');
  /** Spielt an der gewählten Adresse eine Zeitlinie? Die eine Frage hinter Band, Kopf und Transportknopf. */
  const zeitlinieLaeuft=()=>liveAnzeige.spielt(zielAdresse(),jetzt());
  /** Klingt dort stattdessen der Beat des alten Rasters? `laeuft` des Berichts gilt auch für die Zeitlinie, und nach ihrem
   * Halt nennt er sie weiter, bis der Audiothread ihn ausgeführt hat (`laufEndeImStatus`). Diese Nachmeldung ist kein
   * Raster-Beat: Ohne die Frist blitzte der Hinweis bei jedem Halten für vier Bilder auf. */
  const NACHLAUF_MS=2000;
  let zeitlinieZuletzt=-Infinity;
  const rasterBeat=()=>{
    if (!rasterLaeuft) { zeitlinieZuletzt=-Infinity; return false; }
    if (zeitlinieLaeuft()) { zeitlinieZuletzt=jetzt(); return false; }
    return jetzt()-zeitlinieZuletzt>NACHLAUF_MS;
  };
  const rasterAnsichten = [];
  // Takte, die kreisen: Was gilt, steht in `seq-kreis-modell.js`; hier hängt es an Engine, Muster und Ansichten.
  const kreis=ruesteKreis({
    zeigt:()=>{ const info=bereit && rasterBindung && ort===zielAdresse() ? client.standInfo() : null;
      return info ? {adresse:ort,projekt:info.name,muster:rasterBindung.muster,nr:platz+1,schritte:Math.ceil(rasterBindung.schritte),ppq:rasterBindung.ppq} : null; },
    lauf:adresse=>liveAnzeige.lauf(adresse), kopfAus:adresse=>liveAnzeige.kreisAus(adresse),
    sende:(adresse,ziel)=>befehlWarten(seqKreis(neueId(),ziel,adresse==='global'?null:adresse),'ok',3000,'Die Engine hat den Kreis nicht bestätigt.'),
    wahl:()=>rack?.takteWahl?.()??null, ansichten:()=>rasterAnsichten, melde:satz=>zeigeStand(satz,null),
    hier:()=>{ const o=ortStand.aktuell(); return o.laeuft ? o.tick*4/o.ppq : startpunkt()??rack?.seitenStart?.()??0; },
    // Im Stand beginnt es gleich dort; ist der Start gesperrt, bleibt der Kreis stehen und gilt beim nächsten.
    starte:()=>{ if (transport && !transport.disabled) losgehen(false,true); },
  });
  let abschnitte = null;
  const rasterStand = (ohne = null) => [...rasterAnsichten,abschnitte].filter(r=>r&&r!==ohne).reduce((s,r)=>{
    const z=r.zustand?.()??{};
    return {geste:s.geste||!!z.geste,pending:s.pending||!!z.pending,entwurf:s.entwurf||!!z.entwurf};
  },{geste:false,pending:false,entwurf:false});
  const feedback = () => {
    const z=rasterStand();
    // Ein Klang- oder Aktivierungsfehler bleibt ein Fehler, bis er behoben ist: „gesichert“ eines
    // Notengriffs setzt `statusFehler` zurück, diese beiden nicht.
    return sichert||schreibweg.zustand()==='sichert'?'saving':fremd?'conflict':klangFehler||aktivFehler?'error':statusFehler
      ?? (liveWartet?'activating':aufnahme.zustand().offen||z.entwurf||z.geste||klangVersion!==klangGesichert||tempo!==null?'draft':'idle');
  };
  async function sichern(tat) {
    sichert=true; zeigeStand('Wird gespeichert …'); zeichneSteuerung();
    try { return await tat(); }
    finally {
      const s=client.standInfo();
      if (s?.varianteVon) { merken(s.name,s.adresse); liste.value=s.name; projektwahl.offen(s.name); }
      sichert=false; zeichneSteuerung();
    }
  }
  // Ansicht, Stimme, Klang und der Weg zum Pult sperrt nur, was ungesicherte Arbeit verlöre (Aufnahme, Auftrag, Geste,
  // Entwurf). Der Satz nennt den Grund samt Ausweg; die Sperrzeile am Muster bietet den Griff dazu an.
  function darfWechseln({zumPult=false,still=false}={}) {
    const laedt=zumPult&&beschaeftigt&&dokumentWechselt;
    const sperre=seqWechselSperre({...rasterStand(),aufnahme:aufnahme.zustand(),beschaeftigt:beschaeftigt&&!laedt,dokumentWechselt:dokumentWechselt&&!laedt});
    if (!sperre || still) return !sperre;
    zeigeStand(seqSperrSatz(sperre,'Wechsel')); versuch();
    return false;
  }
  function merken(name, seq=ort) { try { localStorage.setItem(merker(seq),name); } catch { /* Private Ablage. */ } }
  function gemerkt(seq) { try { return localStorage.getItem(merker(seq)); } catch { return null; } }
  /**
   * `amFortschritt`: Die Frist ist dann eine Funkstille-Frist — jeder Fortschritt des eigenen
   * Exports startet sie neu. Ein langer Stemexport reißt so nicht an einer festen Zeit.
   */
  function befehlWarten(command,antworttyp='seqZeitlinie',frist=20000,fristsatz='Die Engine hat den Notenplan nicht bestätigt.',{amFortschritt=false}={}) {
    return new Promise((resolve,reject) => {
      const ablauf=()=>{quittungen.delete(command.id);reject(Error(fristsatz));};
      const eintrag={resolve,reject,timeout:setTimeout(ablauf,frist),adresse:command.seqDeck??'global',antworttyp};
      if (amFortschritt) eintrag.wache=()=>{clearTimeout(eintrag.timeout);eintrag.timeout=setTimeout(ablauf,frist);};
      quittungen.set(command.id,eintrag);
      try {
        if (senden(command)) return;
        throw Error('Keine Verbindung zur Engine.');
      } catch(e) { clearTimeout(eintrag.timeout); quittungen.delete(command.id); reject(e); }
    });
  }
  /**
   * Wo der laufende Plan steht, wenn sein Nachfolger einsetzt (in Takten).
   * `seqZeitlinieAktivieren` ersetzt den Plan immer ganz; ohne `abTakt` beginnt der
   * Nachfolger am Musteranfang. Ohne frischen Messpunkt gilt die letzte eigene
   * Angabe.
   */
  function laufTakt() {
    if (!spielend) return null;
    const bpm=tempoVon(klingendesMuster), ppq=rasterBindung?.ppq??960;
    const t=jetzt(), takteJeMs=bpm/240000;
    const ticks=liveAnzeige.voraus(ort??zielAdresse(),t,bpm*ppq/60000);
    const takt=ticks!==null ? ticks/(ppq*4)
      : laufAnker ? laufAnker.takt+(t-laufAnker.zeit)*takteJeMs : null;
    if (takt===null) return null;
    laufAnker={takt,zeit:t};
    return takt+LIVE_VORLAUF_MS*takteJeMs;
  }
  const mitLaufstelle=(wahl,sprung=false)=>{
    const takt=wahl.spielen && !sprung ? laufTakt() : null;
    if (sprung) { laufAnker=null; return wahl; }
    // Läuft der Plan schon und wird kein Klang geladen, ist es ein Tausch im Lauf: nahtlos. Das Klangladen
    // ersetzt den Plan ohnehin.
    const tausch=wahl.spielen && spielend && !wahl.klangLaden ? {nahtlos:true,
      ...(wartendesMuster!==null && wahl.wechselTakte===undefined ? {wechselTakte:wahlTakte} : {})} : {};
    return takt===null ? {...wahl,...tausch} : {...wahl,...tausch,abTakt:takt};
  };
  // `folgen`: Die Engine plant die Zeitlinie nach jedem Schreiben selbst neu. Kennt sie das Feld nicht (älterer Stand,
  // Parsefehler) oder fehlt es in der Quittung, gilt für diese Verbindung der Rückfall des Schreibwegs: nach leerer
  // Schlange einmal aktivieren, im Lauf `nahtlos`.
  let folgenUnbekannt=false, folgt=false;
  // Eine Aktivierung ohne Klangladen ersetzt sie nur, wenn sie selbst etwas sagt (Klang nachgeladen oder nicht).
  let klangSaetze={projekt:null,saetze:[]};
  function klangSaetzeMerken(projekt,wahl,q) {
    const saetze=Array.isArray(q?.hinweise) ? q.hinweise.filter(s=>typeof s==='string') : [];
    if (wahl?.klangLaden || saetze.some(s=>!seqStillerSatz(s)) || klangSaetze.projekt!==projekt) klangSaetze={projekt,saetze};
  }
  /**
   * Der Satz über eine fehlende Datei steht in jeder Meldung, bis wieder ein Klang geladen ist. Nach einem Neuladen der
   * Seite und in einer zweiten Sitzung ist sie der einzige Weg, auf dem er ankommt: Spielt das Stück schon, lädt dort
   * niemand den Klang.
   */
  function stilleMerken(e) {
    const offen=client.roh()?.name;
    if (!e?.aktiv || !e.projekt || (offen && offen!==e.projekt)) return;
    const still=(Array.isArray(e.hinweise)?e.hinweise:[]).filter(s=>typeof s==='string' && seqStillerSatz(s));
    const alt=klangSaetze.projekt===e.projekt ? klangSaetze.saetze : [];
    const saetze=[...alt.filter(s=>!seqStillerSatz(s)),...still];
    if (klangSaetze.projekt!==e.projekt || saetze.join('\n')!==alt.join('\n')) klangSaetze={projekt:e.projekt,saetze};
  }
  /**
   * Die Klanghinweise je Spur des offenen Projekts: aus der Quittung von `PUT /projekt` (`klangHinweise` im Stand des
   * Clients) und aus der letzten Aktivierung, für die Rackzeile (Option `klangHinweise` der Raster) und den Zustand.
   * Einmal je Stand gerechnet.
   */
  const KEINE_SAETZE=Object.freeze([]);
  let hinweisMerk=null;
  function klangHinweise() {
    const s=client.roh();
    if (!s || !bereit) return {jeSpur:[],allgemein:[]};
    const saetze=klangSaetze.projekt===s.name ? klangSaetze.saetze : KEINE_SAETZE;
    if (hinweisMerk?.s===s && hinweisMerk.revision===s.revision && hinweisMerk.saetze===saetze) return hinweisMerk.r;
    hinweisMerk={s,revision:s.revision,saetze,
      r:seqKlangHinweiseJeSpur(s.projekt,s.adresse,{datei:s.klangHinweise??[],klang:saetze})};
    return hinweisMerk.r;
  }
  /** Der Satz über eine fehlende Klangbank, einmal je Stand gerechnet: Er sieht die Noten durch, und das Band fragt in jedem Bild. */
  let bankMerk={r:null,satz:null};
  function stilleBank() {
    const r=klangHinweise();
    if (bankMerk.r!==r) bankMerk={r,satz:r.jeSpur.length?seqStilleBaenke(client.roh()?.projekt,r.jeSpur):null};
    return bankMerk.satz;
  }
  // Ein gebautes Stück hören, bevor es geschrieben ist. Der Befehl geht an `aktivierung` vorbei: Er folgt der Datei nicht.
  const probehoeren=erstelleStueckHoeren({kennung:sitzung,
    // Er wartet auch auf einen Auftrag (Zurück, das Sichern nach einem Tempozug): Meist ist es der, wegen dem er neu plant. Spielt noch der Beat des
    // alten Rasters, übernimmt erst das Studio.
    fertig:async()=>{ await schreibweg.fertig(); await wennFrei(); if (uebernahmeOffen || (rasterLaeuft && !spielend)) await liveAktivieren(true,true); },
    stand:()=>{ if (!musterSperre() && ort==='global') return client.standInfo(); versuch(); return null; },
    sende:(wahl,beginnt)=>{ if (beginnt) kreis.aus(); else if (!wahl.nahtlos) kreis.springt(wahl.abTakt); return befehlWarten(seqZeitlinieAktivieren(neueId(),client.standInfo().name,{klangLaden:false,spielen:true,...wahl})); },
    // Die Anzeige merkt sich nur wenige Stände. Danach meldet sich der der Datei wieder als jüngster, sonst verdrängten ihn acht Würfe.
    zeige:dok=>{ liveAnzeige.dokument('global',dok,jetzt()); liveDokument=null; }, meldung:()=>laufMeldungen.get('global')??null, stelle:laufTakt,
    spiele:takt=>liveAktivieren(false,true,takt,true,{sprung:true}), halte:()=>stoppSofort('global'),
    // Spielt dieses Stück schon, trägt die Engine seinen Klang. Ihn noch einmal zu laden, hielte nur die Musik an.
    klang:()=>!(spielend && liveProjekt===client.standInfo()?.name) && liveAktivieren(true,false),
    sage:satz=>zeigeStand(`${client.standInfo()?.name??''} · ${klartext(satz)}`,'error')});
  /** Klingt gerade ein Vorschlag, und wird hier das Stück bearbeitet? Der Sequenzer eines Decks geht seinen eigenen Weg. */
  const vorschlagHaelt=()=>ort==='global' && probehoeren.haelt();
  /** Die Antwort auf den letzten Wechsel, der auf eine Eins wartet: `restTakte` sagt, wie lange noch. Der Drop landet auf derselben. */
  let wechselAntwort=null;
  async function aktivierung(projekt,wahl) {
    const mitFolgen=!folgenUnbekannt;
    // Eine Musterwahl, die noch nicht in der Datei steht, geht mit jedem Befehl mit.
    wahl={...client.musterWahlOffen(projekt),...wahl};
    if (wahl.klangLaden) klangDa=klangMarke();
    try {
      const q=await befehlWarten(seqZeitlinieAktivieren(neueId(),projekt,{...wahl,...(mitFolgen?{folgen:true}:{})}),
        'seqZeitlinie',AKTIVIERUNG_FRIST_MS);
      if (mitFolgen && q?.folgen!==true) folgenUnbekannt=true;
      klangSaetzeMerken(projekt,wahl,q);
      if (wahl.wechselTakte) wechselAntwort=q;
      return q;
    } catch(e) {
      if (wahl.klangLaden) klangDa='';
      if (!mitFolgen || e?.message!==BEFEHL_UNLESBAR) throw e;
      folgenUnbekannt=true;
      return aktivierung(projekt,wahl);
    }
  }
  // `katalog`: die Reglertafel der Gerätestimmen kommt aus dem Katalog der Engine, den das Rack ohnehin lädt.
  const client=erstelleSeqProjektClient({token,sitzung,fehlt:name=>void papierkorb.suche(name).then(neu=>{ if (neu) zeichneKlangzustand(); }),aktivieren:wunsch=>aktivierung(
    wunsch.projekt,mitLaufstelle({...wunsch,klangLaden:false,spielen:spielend})),katalog:()=>geraeteRack?.katalog?.()??null});
  // Rack und Piano Roll schreiben Noten nur über diese Schlange: sichtbar im selben Bild, gesendet im Hintergrund,
  // nichts gesperrt.
  let sichtFolge=0;
  let nachtragWort='';
  // `folgt` gilt nur, solange die gefolgte Zeitlinie dieses Projekt spielt.
  const schreibweg=erstelleSchreibweg({client,lesbar:klartext,folgt:()=>folgt && !!liveProjekt && liveProjekt===client.standInfo()?.name,
    // Klingt gerade ein Vorschlag, hat er den neuen Stand eben gelesen und plant selbst.
    aktivieren:()=>vorschlagHaelt() || liveAktivieren(),
    // Eine Klang-Tat (Geräteknopf loslassen, Doppelklick, Preset, Klang je Muster) ändert keine Zeit; die laufende
    // Zeitlinie gilt für die neue Revision weiter, wie nach `klangSichern`.
    klangTatBestaetigt:r=>{laufBindung=laufBindungNachKlangTat(laufBindung,r);}});
  schreibweg.abonniere((grund,info)=>{
    sichtFolge++;
    const name=client.standInfo()?.name, vorn=name?`${name} · `:'';
    // Eine Gerätetat ist kein Notengriff.
    const zurueck=info.losart==='noten'||!info.losart?'Note zurückgesetzt':'Wert zurückgesetzt';
    // Vorn steht, woran es hing: Regler, Spur und Muster aus dem abgelehnten Auftrag.
    const satz=info.gescheitert?meldungMitOrt(meldungOrt(info.auftrag,namenJetzt()),info.satz):info.satz;
    if (grund==='eigen') { nachtragWort=''; if (jetzt()-klageZeit>3000) klageSatz=''; zeigeStand(`${vorn}sichert …`,null); }
    else if (grund==='fehler') zeigeStand(`${vorn}${satz} · ${zurueck}`,'error');
    // Gescheitert heißt: dieses Los zurück auf den bestätigten Stand.
    else if (grund==='konflikt') zeigeStand(`${vorn}${satz} · ${info.gescheitert?zurueck:'eigene Änderung dort verworfen'}`,
      info.gescheitert?'conflict':null);
    else if (grund==='bestaetigt' && info.stand==='gesichert') { papierkorb.vergiss(); if (!liveWartet) zeigeStand(`${vorn}gesichert`,null); }
    // Gesagt wird beim Loslassen, nicht erst mit der Bestätigung: Dann hält die Hand den Regler vielleicht schon wieder, und er spränge
    // zurück. Ob der ganze Klang kommt, entscheidet das Bestätigte, nach „Zurück“ und „Vor“ `nachVerlaufLive`.
    if (!stimmenLive.zieheNach(schreibweg.projekt()) && grund==='bestaetigt') { stimmenLive.vergiss(); klangLadenOffen='global'; klangLadenNachholen(); }
    zeichneSteuerung();
  });
  // Was noch auf seine Quittung wartet, überlebt ein Neuladen: beim Verlassen sofort, sonst höchstens alle 120 ms.
  const tagebuch=erstelleTagebuch();
  let tagebuchWartet=false;
  const insTagebuch=()=>{ tagebuchWartet=false; tagebuch.schreibe(client.standInfo()?.name??null,[...schreibweg.offeneNoten(),...schreibweg.offeneWerte(tempo)]); };
  const tagebuchBald=()=>{ if (!tagebuchWartet) { tagebuchWartet=true; setTimeout(insTagebuch,120); } };
  schreibweg.abonniere(tagebuchBald);
  globalThis.addEventListener?.('pagehide',insTagebuch);
  const variantenbrowser=ruesteSeqVariantenBrowser({host:variantenplatz,token,stand:()=>client.stand(),
    oeffnen:(name,patternId)=>arbeit(async()=>{
      await oeffnen(name,zielAdresse());
      if(patternId) {
        const s=client.roh(),o=seqBesitzer(s.projekt,s.adresse),nr=o.muster.findIndex(m=>m.id===patternId);
        if(nr<0)throw Error('Dieses Muster gehört nicht mehr zu diesem Sequenzer.');
        client.musterWahl({gewaehlt:patternId,spielt:patternId,kette:false}); await sichern(()=>client.musterWahlSichern());
        platz=nr;await liveAktivieren(true);
        const tracks=seqKlangSpuren(s.projekt,s.adresse,o.muster[nr]);waehleStimme(o.spuren.findIndex(t=>t.id===tracks[0].id));
      }
    },{dokumentWechsel:true}),
    bewerten:(rating,kind)=>arbeit(async()=>{
      await klangSichern();await metadatenSichern(p=>seqVarianteBewerten(p,rating,kind));
    }),
  });

  const staende=ruesteSeqStaende({host:projektband,token,projekt:()=>client.standInfo()?.name??null,
    oeffnen:(name,zeit)=>void starte(()=>standOeffnen(name,zeit),{dokumentWechsel:true})});

  // Lesen ohne Kopie: Bank und Verlauf binden nur einen neuen Stand und zeichnen nur aufgeklappt.
  const archiv=ruesteSeqArchiv({el,host:werkzeugflaeche,read:()=>client.roh(),liste:()=>client.verlaufListe(),
    change:(mutator,live)=>werkzeugTat(musterAendern(mutator,live)),
    history:tat=>{
      if (!musterBedienbar()) {versuch();return Promise.resolve();}
      return werkzeugTat(starte(async()=>{
        await klangSichern();const vorher=client.roh()?.projekt;await projektVerlauf(tat);await nachVerlaufLive(vorher);
      }));
    }});
  const notenauswahl=ruesteSeqAuswahl({host:werkzeugflaeche,client,quelle,
    bereit:()=>musterBedienbar()&&!rasterStand().entwurf&&!rasterStand().geste,
    auswaehlen:ids=>rasterAnsichten.forEach(r=>r.auswaehlen?.(ids)),
    aendern:(mutator,mitKlang=false)=>werkzeugTat(arbeit(async()=>{
      await klangSichern();await sichern(()=>client.aendere(mutator));await liveAktivieren(mitKlang);
    })),
    loesen:auswahl=>werkzeugTat(arbeit(async()=>{
      await sichern(()=>client.konfliktLoesen(auswahl));fremd=null;statusFehler=null;
      await liveAktivieren(true);
    },{entwurfVerwerfen:true})),
  });
  let quelleMerk=null, bindungMerk=null;
  // Die gewählten Spuren nach Kennung, jüngste zuerst. `spurHalt` ist die Folge vor dem Schritt und gilt, solange er läuft;
  // danach wählt `arbeit` die Nummer `spurZiel`.
  let spurFolge=[], spurHalt=null, spurZiel=-1;
  const spurNummer=(folge,spuren)=>{ const da=folge.find(id=>spuren.some(t=>t.id===id)); return spuren.findIndex(t=>t.id===da); };
  function quelle() {
    // Lesen ohne Kopie (`roh`): Bei einem Projekt von Megabytes kostete die Kopie je Griff mehr als der Griff selbst.
    const s=client.roh(); if (!s || !bereit || s.nachladenNoetig) return null;
    const owner=seqBesitzer(s.projekt,s.adresse);
    const da=id=>owner.spuren.some(t=>t.id===id), gewaehlt=spurHalt?.find(da) ?? owner.spuren[stimme()]?.id;
    let track=gewaehlt ?? owner.spuren[0]?.id;
    if (!spurHalt && gewaehlt && gewaehlt!==spurFolge[0]) spurFolge=[gewaehlt,...spurFolge.filter(id=>id!==gewaehlt)].slice(0,8);
    const schutz=s.projekt.extensions?.favoriteProtection??{};
    musterStand={muster:owner.muster.map(m=>({id:m.id,name:m.name,noten:m.notes.length,
      geschuetzt:!!schutz.project||!!schutz.patternIds?.includes(m.id)})),spielend:owner.zustand.playingPatternId};
    const musterGeschuetzt=!!schutz.patternIds?.includes(owner.muster[platz]?.id);
    schutzWort(musterschutz,'Muster',musterGeschuetzt);
    musterschutz.setAttribute('aria-pressed',String(musterGeschuetzt));
    schutzWort(fassungsschutz,'Fassung',!!schutz.project);
    fassungsschutz.setAttribute('aria-pressed',String(!!schutz.project));
    kopierhinweis();
    // Gerechnet je Stand und Muster, nicht je Spurklick.
    if (bindungMerk?.projekt!==s.projekt || bindungMerk.adresse!==s.adresse || bindungMerk.platz!==platz) {
      bindungMerk={projekt:s.projekt,adresse:s.adresse,platz};
      try {
        const wahl=klangSchalter(s,owner.muster[platz].id);
        klangbindung.textContent=wahl ? wahl.eigen?'Eigener Klang':'Grundklang' : seqKlangKurz(s.projekt,s.adresse,owner.muster[platz]);
        klangbindung.title=!wahl ? seqKlangText(s.projekt,s.adresse,owner.muster[platz])
          : wahl.eigen ? 'Dieses Muster hat seine eigenen Reglerstellungen; drehen wirkt nur hier.'
            : 'Dieses Muster spielt den gemeinsamen Klang; drehen wirkt in allen Mustern ohne eigenen Klang.';
        abzweigen.hidden=!wahl&&klangbindung.textContent==='Eigener Klang';
        abzweigen.textContent=!wahl?'Spuren verdoppeln':wahl.eigen?'Grundklang nehmen':'Eigener Klang';
        abzweigen.title=!wahl ? 'Dieses Muster bekommt eigene Spuren mit einer Kopie seines Klangs. Die anderen Muster bleiben, wie sie sind.'
          : wahl.eigen ? 'Den eigenen Klang dieses Musters verwerfen: Es spielt wieder den gemeinsamen.'
            : 'Dieses Muster bekommt eigene Reglerstellungen für alle Geräte. Die anderen Muster bleiben, wie sie sind.';
        abzweigen.setAttribute('aria-label',abzweigen.title);
      }
      catch { klangbindung.textContent='Klangbindung unvollständig – dieses Muster nennt eine Stimme, die es nicht mehr gibt. Noten und Länge bleiben bearbeitbar.'; }
    }
    stelleWahl(musterwertung,String(s.projekt.extensions?.variantRatings?.[owner.muster[platz].id]??0));
    // Die Sicht des Schreibwegs: bestätigt und alles, was noch unterwegs ist.
    // Eine Quelle je Arbeitsstand: Rückgabe des Griffs und die Bindung im nächsten Bild sind dasselbe Objekt, und die
    // Ansichten erkennen es, ohne die Notenliste erneut zu vergleichen.
    const arbeitsstand=schreibweg.projekt();
    if (arbeitsstand!==s.projekt) {
      // Tauscht ein Griff, der noch unterwegs ist, die gewählte Spur aus, steht auf ihrem Platz schon die neue.
      const dort=seqBesitzer(arbeitsstand,s.adresse).spuren;
      if (!dort.some(t=>t.id===track)) track=(dort[stimme()]??dort[0])?.id;
    }
    if (quelleMerk?.stand===s && quelleMerk.projekt===arbeitsstand && quelleMerk.platz===platz && quelleMerk.track===track) return quelleMerk.q;
    const q={...client.quelleAus(arbeitsstand,platz,track),verlauf:s.verlauf};
    quelleMerk={stand:s,projekt:arbeitsstand,platz,track,q};
    return q;
  }
  // Die Kette der gebundenen Dateifassung als Folge für `kettenLage`, einmal je
  // Fassung gerechnet statt in jedem Bild. Ohne Kette ist sie leer.
  let kettenSchluessel=null, kettenWert=[];
  /** Eine Musterwahl schaltet die Kette ab, bevor die Datei eine neue Revision hat. */
  const ketteAn=()=>{ const p=client.roh()?.projekt;
    return !!(ort==='global' ? p?.globalSequencer?.state : p?.decks?.find(d=>d.address===String(ort).charCodeAt(0)-97)?.sequencer)?.chainEnabled; };
  function kettenFolge() {
    const info=client.standInfo(), key=`${ort}:${info?.name}:${info?.revision}:${ketteAn()}`;
    if (key===kettenSchluessel) return kettenWert;
    kettenSchluessel=key; kettenWert=[];
    try {
      // Lesen ohne Kopie: Der Schlüssel wechselt mit jeder Revision, also nach jedem Loslassen eines Knopfs.
      const o=seqBesitzer(client.roh().projekt,ort);
      if (o.zustand.chainEnabled && o.zustand.chain?.length) {
        kettenWert=o.zustand.chain.map(g=>{
          const m=o.muster.find(x=>x.id===g.patternId);
          return {muster:g.patternId,wiederholungen:g.repeats,
            laenge:m ? m.length.tick+(m.length.subTick??0)/4294967296 : 0};
        });
      }
    } catch { kettenWert=[]; }
    return kettenWert;
  }
  /** Reicht der Live-Anzeige jeden gebundenen Dokumentstand: Längen, Kette und Tempo dieser Revision, einmal je Revision
   * gerechnet. Welche Revision gerade klingt, sagt die Engine (`seqZeitlinie`). */
  let liveDokument=null;
  function dokumentMelden() {
    const s=bereit?client.roh():null;
    if (!s?.projekt || (liveDokument?.ort===ort && liveDokument.projekt===s.name && liveDokument.revision===s.revision && liveDokument.an===ketteAn())) return;
    const o=seqBesitzer(s.projekt,s.adresse);
    liveDokument={ort,projekt:s.name,revision:s.revision,an:ketteAn(),bpm:o.zustand.tempoBpm,kette:kettenFolge(),
      tempi:new Map(o.muster.map(m=>[m.id,bpmVon(s.projekt,ort,m.id)])),
      laengen:new Map(o.muster.map(m=>[m.id,m.length.tick+(m.length.subTick??0)/4294967296]))};
    liveAnzeige.dokument(ort,liveDokument,jetzt());
  }
  // ── Der Startpunkt
  // Eine Stelle im gezeigten Muster, an der „Start“ beginnt: je Adresse, Projekt und Muster, nur in dieser Sitzung
  // (keine Datei, keine Revision, kein Rückgängig-Schritt). Ohne ihn startet alles ohne `abTakt`.
  const startpunkte=new Map();
  function startSchluessel() {
    const info=client.standInfo();
    return bereit && info && rasterBindung ? `${ort}|${info.name}|${rasterBindung.muster}` : null;
  }
  function startpunkt() { const k=startSchluessel(); return k===null ? null : startpunkte.get(k)??null; }
  /** Aus Lineal, Doppelklick, „Anfang“ und Pos1. Im Lauf springt nichts: Er gilt beim nächsten Start. */
  function startpunktSetzen(schritt) {
    const k=startSchluessel();
    if (k===null || (schritt!==null && !(Number.isFinite(schritt) && schritt>=0))) return;
    if (schritt===null) startpunkte.delete(k); else startpunkte.set(k,schritt);
    weiter=null;
    const kreisAus=kreis.startpunkt(schritt??0) ? ' · Kreis aus' : '';
    startpunktZeigen();
    if (!statusFehler) zeigeStand(schritt===null ? `Startpunkt am Anfang${kreisAus}`
      : `Startpunkt ${seqStartpunktText(schritt)} · ${spielend?'gilt beim nächsten Start':'Start beginnt dort'}${kreisAus}`);
  }
  function startpunktZeigen() { const s=startpunkt(); for (const r of rasterAnsichten) r.startpunkt?.(s); }
  /** Was die Engine beim Start spielt, ausgelegt für `seqStartTakt`: die Kette der gebundenen Dateifassung, sonst
   * das spielende Muster als Kette aus einem Glied. */
  function startFolge() {
    const kette=kettenFolge();
    if (kette.length) return {folge:kette,kette:true};
    const o=seqBesitzer(client.roh().projekt,ort),m=o.muster.find(x=>x.id===o.zustand.playingPatternId);
    return {folge:m?[{muster:m.id,wiederholungen:1,laenge:m.length.tick+(m.length.subTick??0)/4294967296}]:[],kette:false};
  }
  // ── Weiter, wo der Ton wegblieb
  // Mit dem Ausgabegerät endet der Strom und mit ihm die Zeitlinie. Gemerkt wird die letzte gemessene Stelle, nicht die weitergerollte
  // der Anzeige.
  let letzterTick=null, weiter=null, ton=null;
  const folgeSchluessel=f=>`${ort}|${client.standInfo()?.name}|${f.kette}|${f.folge.map(g=>`${g.muster}:${g.wiederholungen}:${g.laenge}`).join(' ')}`;
  function weiterMerken(projekt) {
    const tick=letzterTick; letzterTick=null; weiter=null;
    if (tick===null || !bereit || !rasterBindung || projekt===null || projekt!==client.standInfo()?.name) return;
    const f=startFolge(), takt=seqWeiterTakt(tick,{ppq:rasterBindung.ppq,folge:f.folge});
    if (takt!==null) weiter={takt,schluessel:folgeSchluessel(f),muster:f.kette?null:f.folge[0].muster};
  }
  /** Die gemerkte Stelle, solange sie gilt, sonst `null`. */
  function weiterAb() {
    if (weiter && (spielend || !bereit || !client.standInfo() || folgeSchluessel(startFolge())!==weiter.schluessel)) weiter=null;
    return weiter;
  }
  /** Nur wenn sie woanders liegt als der gewohnte Start, heißt die Taste anders. */
  const weiterAnders=()=>{ const w=weiterAb(); return w && (w.takt>0 || startpunkt()!==null) ? w : null; };
  /** Dieselbe Stelle für die Positionsanzeige, als Schritt im gezeigten Muster; in einer Kette zählt der Takt über die Glieder. */
  const weiterSchritt=()=>{ const w=weiter && weiterAnders(); return w && w.muster===rasterBindung?.muster ? w.takt*16 : null; };
  /** Der Ton ist nach einem Ausfall oder auf einem anderen Gerät wieder da: Die Standzeile sagt, wo er ist und wo das Stück steht. */
  function tonMelden(audio) {
    const vorher=ton; ton=tonStand(audio);
    if (bereit && !statusFehler && tonGewechselt(vorher,ton)) zeigeStand(tonSatz(ton,weiterAb()?.takt??null));
  }
  /** „Start“ am Startpunkt. Gilt er nicht, beginnt der Lauf am Anfang, und die Standzeile sagt in einem Satz, warum. */
  /** `gewohnt`: „Von vorn“ übergeht die gemerkte Stelle. */
  async function startAmStartpunkt(klangLaden=false,gewohnt=false) {
    gezeigtesGilt();
    // Was kreist, geht jedem anderen Anfang vor, außer einem Startpunkt in ihm; spielt die Folge das Muster nicht, wartet der
    // Kreis darauf.
    const k=gewohnt?null:kreis.offen(), dort=startpunkt();
    const imKreis=k && seqStartTakt(dort!==null && dort>=k.von && dort<k.bis ? dort : k.von,
      {ppq:rasterBindung.ppq,folge:startFolge().folge,muster:rasterBindung.muster});
    if (imKreis && !imKreis.grund) return liveAktivieren(klangLaden,true,imKreis.takt);
    const w=gewohnt?null:weiterAb();
    if (w) return liveAktivieren(klangLaden,true,w.takt||null);
    const s=startpunkt(),f=s===null?null:startFolge();
    const start=f ? seqStartTakt(s,{ppq:rasterBindung.ppq,folge:f.folge,muster:rasterBindung.muster}) : {takt:null,grund:null};
    const ok=await liveAktivieren(klangLaden,true,start.takt);
    if (!ok || !start.grund) return ok;
    const nr=`Muster ${platz+1}`;
    zeigeStand(start.grund==='hinten' ? `Der Startpunkt liegt hinter dem Ende von ${nr} – Start beginnt am Anfang.`
      : f.kette ? `Die Kette spielt ${nr} nicht – Start beginnt am Anfang der Kette.`
      : `Gespielt wird nicht ${nr} – Start beginnt am Anfang.`,null);
    return ok;
  }
  function binden(erzwungen=false, sichtbar=true) {
    const info=client.standInfo(); if (!info || !bereit || info.nachladenNoetig) return;
    const key=`${info.name}:${info.adresse}:${info.revision}:${platz}:${stimme()}:${sichtFolge}`;
    if (erzwungen || key!==gebunden) {
      const q=quelle(); if (!q) return;
      // Töne heißen ab hier, wie das Stück sie schreibt: vor den Ansichten, damit alle gleich schreiben.
      schreibeWieStueck(schreibweg.projekt());
      // Derselbe Name wie im Rack.
      kanalNamen=q.spuren.map(seqSchrittName);
      kanalTonhoehen=q.spuren.map(spur=>Number(spur.content?.instrument?.parameters?.sampleTonhoehe??0));
      // Nach einem Musterwechsel bekommt die Rolle ihre Noten mit dem Dock, in dem sie steht (`dockSpaeter`).
      for (const r of rasterAnsichten) if (r===rack || !dockWartet || erzwungen) r.quelle(q,erzwungen); else rolleWartet=r;
      gebunden=key;
      archiv.bind();
      rasterBindung={muster:q.muster.id,ppq:q.ppq,schritte:q.rolle.schritte};
      laenge.max=String(seqTakteHoechstens(q.ppq));
      sichtTakt.max=String(Math.ceil(q.rolle.schritte/16));
      sichtSpur=q.trackId;
      laengeGebunden=String(q.rolle.schritte/16);
      if (document.activeElement!==laenge || erzwungen) laenge.value=laengeGebunden;
      zieleSetzen();
      const o=seqBesitzer(client.roh().projekt,ort);
      // Name und Pausen eines Glieds reisen mit, damit kein alter Griff an der Kette sie verliert.
      kettenglieder=(o.zustand.chain??[]).map(({patternId,repeats,name,pauses,...rest})=>({platz:o.muster.findIndex(m=>m.id===patternId),wiederholungen:repeats,...(name?{name}:{}),...(pauses?.length?{pausen:pauses}:{}),...(Object.keys(rest).length?{rest}:{})}));
      kettenan.checked=!!o.zustand.chainEnabled;
      // Die Liste nur bei anderer Kette neu bauen.
      const kettenSig=`${o.muster.length}|${kettenglieder.map(g=>`${g.platz}x${g.wiederholungen}`).join(',')}`;
      if (kettenSig!==kettenGebaut || erzwungen) { kettenGebaut=kettenSig; kettenliste.replaceChildren();kettenFelder=[];
      for (const [nr,g] of kettenglieder.entries()) {
        const row=el('div','seq-kettenglied'),muster=el('select',''),anzahl=el('input',''),weg=el('button','knopf knopf-schmal','Entfernen');
        for (const [i,m] of o.muster.entries()) {const option=el('option','',`Muster ${i+1}`);option.value=String(i);muster.append(option);}
        muster.value=String(g.platz);anzahl.type='number';anzahl.min='1';anzahl.max='64';anzahl.step='1';anzahl.value=String(g.wiederholungen);
        muster.setAttribute('aria-label',`Muster in Kettenglied ${nr+1}`);anzahl.setAttribute('aria-label',`Wiederholungen in Kettenglied ${nr+1}`);weg.type='button';
        muster.addEventListener('change',()=>ketteSchreiben(kettenglieder.map((g,i)=>i===nr?{...g,platz:Number(muster.value)}:g)));
        anzahl.addEventListener('change',()=>ketteSchreiben(kettenglieder.map((g,i)=>i===nr?{...g,wiederholungen:Number(anzahl.value)}:g)));
        weg.addEventListener('click',()=>ketteSchreiben(kettenglieder.filter((_,i)=>i!==nr)));
        if (typeof symbol==='function' && typeof globalThis.document?.createElementNS==='function') {
          weg.className+=' seq-kettenweg';weg.replaceChildren(symbol('x',16));weg.setAttribute('aria-label',`Kettenglied ${nr+1} entfernen`);
        }
        row.append(el('span','',`${nr+1}.`),muster,el('span','','×'),anzahl,weg);kettenliste.append(row);kettenFelder.push(muster,anzahl,weg);
      } }
      abschnitte?.binden(erzwungen);
    }
    // Gesperrt, beschriftet und mit Grund versehen werden die Knöpfe in
    // `zeichnePlaetze` — in jeder Runde, nicht nur, wenn hier gebunden wird. Verborgen
    // braucht es kein Bild.
    if (!sichtbar || !musterStand) return;
    for (const k of platzknoepfe()) {
      const nr=Number(k.dataset.platz), gewaehlt=nr===platz;
      const setze=(name,wert)=>{ if (k.dataset[name]!==wert) k.dataset[name]=wert; };
      setze('bearbeitet',String(gewaehlt));
      // Dieselben acht Knöpfe zeichnet auch das alte Raster in index.js, jede Runde,
      // nach seinem Platz.
      setze('seqPlatz',String(gewaehlt));
      setze('seqGeschuetzt',String(!!musterStand.muster[nr]?.geschuetzt));
      const text=`${nr+1}${musterStand.muster[nr]?.geschuetzt?' ★':''}`;
      // Der neue Text nimmt das Punktbild mit; die nächste `zeichneSteuerung` baut es wieder.
      if (k.textContent!==text) { k.textContent=text; belegungStand=null; delete k.dataset.seqKreis; }
      if (k.getAttribute('aria-pressed')!==String(gewaehlt)) k.setAttribute('aria-pressed',String(gewaehlt));
      k.classList.toggle('seq-platz-aktiv',gewaehlt);
    }
  }
  // ── Ein Wechsel in zwei Bildern
  // Im ersten stehen Kachel und Raster, im nächsten folgt der offene Reiter des Docks. Wer schneller weiterklickt, überspringt das
  // Dock der Muster und Spuren dazwischen.
  let dockWartet=false, dockRunde=0, rolleWartet=null, kopfStatus=null;
  function dockSpaeter() {
    const runde=++dockRunde; dockWartet=true;
    nachDemBild(()=>{
      if (runde!==dockRunde) return;
      dockWartet=false; rolleFolgt();
      if (istOffen()) { kopfZeichnen(kopfStatus); dockFolgen(); }
      neuesBild();
    });
  }
  /** Die Rolle bekommt die Noten, die jetzt gelten: mit dem Dock, oder davor, wenn der Griff selbst sie öffnet. */
  function rolleFolgt() { const r=rolleWartet, q=r && quelle(); rolleWartet=null; if (q) r.quelle(q); }
  /** Die Rolle über die ganze Höhe: Sie geht mit den Noten der eben gewählten Spur auf, nie mit denen der vorigen. */
  function rolleOeffnen(nr) { rolleFolgt(); oeffnePianoRoll(nr); }
  /** Eine Spur, im Raster gewählt, auch mit dem Druck, der dort eine Note setzt: Ihre Zeile steht sofort, das Dock folgt. */
  function spurImRaster(nr) {
    const vorher=stimme();
    if (waehleStimme(nr,{gleich:false})===false) return false;
    if (nr!==vorher) { dockSpaeter(); if (bereit && !beschaeftigt && ort===zielAdresse()) binden(); }
    return true;
  }
  let zeitlinieGezeigt=false,ketteJetzt=null;
  /** Das Muster, das auf seine Eins wartet. Geschrieben nur beim Wechsel. */
  let klingendesMuster=null,wartendesMuster=null,wahlTakte=0;
  function wartenZeigen(w) {
    // Die Meldung kommt alle 50 ms neu; die Füllung läuft von selbst und wird nur beim Wechsel gestellt.
    const id=w?.muster ?? null;
    if (id===wartendesMuster) return;
    wartendesMuster=id;
    for (const k of platzknoepfe()) {
      const hier=wartendesMuster!==null && musterStand?.muster[Number(k.dataset.platz)]?.id===wartendesMuster;
      if (hier) k.style.setProperty('--wartezeit',`${Math.max(0,Math.round((w.restTakte??0)*240000/tempoVon(klingendesMuster)))}ms`);
      if (k.dataset.seqSprung!==String(hier)) k.dataset.seqSprung=String(hier);
    }
  }
  /**
   * Die ganze Live-Anzeige des Studios, im vollen wie im schlanken Bild: Laufband, Köpfe, klingender Musterknopf,
   * Kettenleiste und Ort. Was zu zeigen ist, entscheidet `liveLage`; hier wird nur geschrieben.
   */
  function kopfZeichnen(s) {
    kopfStatus=s;
    const info=client.standInfo(), seq=zielAdresse(), gebundenHier=bereit && ort===seq;
    dokumentMelden();
    // Der Beat des alten Rasters spielt ein anderes Muster: Er bekommt nur das Laufband (`rasterSchritt` ist
    // `laufenderSchritt` des Pults), nie einen Kopf in Rack und Piano Roll.
    const lage=liveAnzeige.lage({adresse:seq,offen:gebundenHier?info?.name??null:null,
      gezeigt:gebundenHier && rasterBindung ? {muster:rasterBindung.muster,ppq:rasterBindung.ppq,
        laenge:liveDokument?.laengen.get(rasterBindung.muster)??0} : null,
      rasterSchritt:rasterLaeuft ? rasterSchritt(s)??null : null},jetzt());
    zeitlinieGezeigt=lage.spielt;
    for (const r of rasterAnsichten) { r.abspielkopf(lage.kopf,lage.runde??null); r.zeichne?.(); }
    kreis.zeige(lage.kopf);
    const kreist=kreis.wo();
    if (musterStand) for (const k of platzknoepfe()) {
      kreisAnKachel(k,musterStand.muster[Number(k.dataset.platz)]?.id,kreist);
      const klingt=String(lage.klingt!==null && musterStand.muster[Number(k.dataset.platz)]?.id===lage.klingt);
      if (k.dataset.klingt!==klingt) k.dataset.klingt=klingt;
      if (k.dataset.seqKlingt!==klingt) k.dataset.seqKlingt=klingt;
    }
    klingendesMuster=lage.klingt; wartenZeigen(lage.wartet);
    if (rasterBindung && !dockWartet) {
      // `transport`: Läuft an dieser Adresse überhaupt etwas — eine Zeitlinie, gleich welchen Projekts, oder der alte
      // Raster-Beat? Nur im Stand spielen die Trommelknöpfe der Gerätefenster an.
      const laeuft=lage.kopf!==null, ab=laeuft ? lage.kopf : (weiterSchritt() ?? rack?.seitenStart?.() ?? 0);
      ortStand.setze({musterNr:platz+1,musterId:rasterBindung.muster,ppq:rasterBindung.ppq,laeuft,
        seite:rack?.seitenStart?.()??null,kreis:lage.klingtKreis??null,tick:Math.floor(ab*rasterBindung.ppq/4),laengeTicks:Math.round((rasterBindung.schritte??16)*rasterBindung.ppq/4),
        spielt:lage.hier,klingt:lage.klingt,klingtTick:lage.klingtTick,runde:lage.runde??null,klingtRunde:lage.klingtRunde??null,versatzMs:liveAnzeige.versatzMs(),transport:lage.spielt||rasterLaeuft});
    }
    laufAnzeige?.(lage.band);
    ketteJetzt=lage.kette;
    if (!kettenleiste) return;
    // Die Kettenleiste: Spielt die Kette, füllt sich das laufende Glied über alle seine Wiederholungen; sonst zeigt
    // ein 2-px-Streifen den Lauf. Die Leiste schreibt nur bei neuem Pixel.
    kettenleiste.kopf(probehoeren.hoert() ? {streifen:lage.kette?.streifen??0} : lage.kette);
    // Ein Klick auf einen Block setzt den Startpunkt erst, wenn sein Muster gebunden ist (der Startpunkt gehört dem
    // gezeigten Muster, `startSchluessel`); nach vier Sekunden ohne Bindung verfällt der Wunsch.
    if (startWunsch) {
      if (jetzt()>startWunsch.bis) startWunsch=null;
      else if (rasterBindung && musterStand?.muster?.[startWunsch.nr]?.id===rasterBindung.muster) {
        const s0=startWunsch.schritt; startWunsch=null; startpunktSetzen(s0);
      }
    }
  }
  function zeichneSteuerung() {
    notenauswahl.zeichnen();
    aufnahme.pruefen(jetzt());
    // Der Griff der Klappe sagt, was in ihr wartet: ein Feldkonflikt vor einer laufenden Tat. Zugeklappt bleibt sie
    // trotzdem.
    const konfliktOffen=!!notenauswahl.offen?.();
    const griffArt=konfliktOffen?'konflikt':werkzeugLaeuft>0?'laeuft':'';
    if ((werkzeugklappe.dataset.zustand??'')!==griffArt) {
      werkzeugklappe.dataset.zustand=griffArt;
      const wort=griffArt==='konflikt'?'Feldkonflikt offen':griffArt==='laeuft'?'läuft …':'';
      const bild=griffArt&&typeof symbol==='function'?symbol(griffArt==='konflikt'?'warnung':'verbindet',16):null;
      if (bild) griffzustand.replaceChildren(bild); else griffzustand.textContent=wort?` · ${wort}`:'';
      werkzeuggriff.setAttribute('aria-label',wort?`Muster-Werkzeuge · ${wort}`:'Muster-Werkzeuge');
    }
    const info=client.standInfo(),passend=bereit && ort===zielAdresse() && !info?.nachladenNoetig, draft=rasterStand();
    archiv.disabled(!musterBedienbar());
    // Die Zeile nennt Projekt und Muster beim Namen (eigener Name oder „Muster 3“); die Kennungen stehen nur im Titel.
    const kontext={projekt:info?.name,muster:rasterBindung?.muster,
      bindung:laufBindung?{...laufBindung,projekt:liveProjekt}:null,spielend,
      raster:rasterBeat()?klangStatus?.klingt??null:null};
    const kontextText=seqKontextText({...kontext,plaetze:musterStand?.muster??[]});
    if(kontextAnzeige.textContent!==kontextText)kontextAnzeige.textContent=kontextText;
    const kontextTitel=seqKontextTitel(kontext);
    if(kontextAnzeige.title!==kontextTitel)kontextAnzeige.title=kontextTitel;
    // Sichtbar nur, wenn etwas anderes klingt als das bearbeitete Projekt: ein fremdes Projekt oder der Raster-Beat
    // des Pults. Der ganze Satz steht im Titel und weiter in der Kontextzeile (für Vorleser).
    const fremdeQuelle=spielend&&!!liveProjekt&&liveProjekt!==info?.name, rasterQuelle=rasterBeat();
    const rasterNr=klangStatus?.klingt;
    const hinweisText=fremdeQuelle?`Es spielt ${seqProjektAnzeige(liveProjekt)}`
      :rasterQuelle?(Number.isInteger(rasterNr)?`Es spielt Raster-Muster ${rasterNr+1}`:'Es spielt der Raster-Beat'):'';
    if(kontextHinweisText.textContent!==hinweisText)kontextHinweisText.textContent=hinweisText;
    if(kontextHinweis.hidden!==!hinweisText)kontextHinweis.hidden=!hinweisText;
    if(kontextHinweis.title!==kontextText)kontextHinweis.title=kontextText;
    // Das Punktbild der Musterkacheln: je Platz die sechzehn Schritte des ersten Takts, voll mit mindestens einer Note
    // in irgendeiner Spur. Gerechnet nur bei neuer Revision, kein Parse und keine Suche je Bild.
    const belegQuelle=bereit?client.roh?.():null;
    const belegKey=belegQuelle?.projekt?`${belegQuelle.adresse}|${info?.name}|${info?.revision}`:'leer';
    const kacheln=platzknoepfe();
    if(belegKey!==belegungStand&&kacheln.length){
      belegungStand=belegKey;
      let muster=[];
      try { muster=belegQuelle?.projekt?seqBesitzer(belegQuelle.projekt,belegQuelle.adresse).muster??[]:[]; } catch { muster=[]; }
      const ppq=belegQuelle?.projekt?.ppq||960;
      for(const k of kacheln){
        const an=punktbildVon(muster[Number(k.dataset.platz)],ppq);
        let bild=k.querySelector?.('.seq-platz-bild');
        if(!bild&&typeof k.append==='function'){
          bild=el('span','seq-platz-bild');bild.setAttribute('aria-hidden','true');
          for(let i=0;i<16;i++)bild.append(el('i',''));
          k.append(bild);
        }
        for(const [i,p] of [...(bild?.children??[])].entries()){ if(p.dataset&&p.dataset.an!==String(an[i]))p.dataset.an=String(an[i]); }
        const leer=String(!an.some(Boolean));
        if(k.dataset&&k.dataset.leer!==leer)k.dataset.leer=leer;
        // Klang je Muster: Trägt das Muster seinen eigenen Klang, steht das Symbol an der Kachel. Eigenes
        // Tempo: Beschriftung und Hinweis der Kachel nennen es.
        const bpm=eigenesTempo(muster[Number(k.dataset.platz)]),eigenesBpm=bpm===null?'':tempoText(bpm);
        if(k.dataset&&(k.dataset.eigentempo??'')!==eigenesBpm)k.dataset.eigentempo=eigenesBpm;
        const eigen=String(!!eigenerKlang(belegQuelle?.projekt,muster[Number(k.dataset.platz)]?.id));
        if(k.dataset&&k.dataset.eigenklang!==eigen){
          k.dataset.eigenklang=eigen;
          if(eigen==='true'&&!k.querySelector?.('.seq-platz-klang')&&typeof k.append==='function'){
            const marke=el('span','seq-platz-klang');marke.setAttribute('aria-hidden','true');marke.append(symbol('musterklang',12));k.append(marke);
          }
        }
      }
    }
    // Die Kettenleiste bekommt Daten nur bei neuer Revision, anderer Kette, anderem Platz oder Startpunkt — kein Parse
    // und kein Schreibzugriff je Bild. Länge je Glied aus dem Projekt, Punktbild wie die Kacheln.
    if (kettenleiste) {
      const sp=startpunkt(), kKey=`${belegKey}|${kettenGebaut}|${kettenan.checked}|${platz}|${sp}`;
      if (kKey!==kettenleisteStand) {
        kettenleisteStand=kKey;
        let muster=[];
        try { muster=belegQuelle?.projekt?seqBesitzer(belegQuelle.projekt,belegQuelle.adresse).muster??[]:[]; } catch { muster=[]; }
        const ppq=belegQuelle?.projekt?.ppq||960;
        const glieder=kettenglieder.map(g=>({...g,
          takte:(muster[g.platz]?.length?.tick??ppq*4)/(ppq*4),punkte:punktbildVon(muster[g.platz],ppq)}));
        const erstes=glieder.findIndex(g=>g.platz===platz&&g.wiederholungen>0);
        kettenleiste.zeichne({glieder,an:kettenan.checked,platz,start:sp!==null&&erstes>=0?{glied:erstes,schritt:sp}:null});
      }
    }
    versionSichern.disabled=!bedienbar||!passend||beschaeftigt||feedback()!=='idle'||wiederverbinden||kontextPrueft;
    variantenbrowser.sperren(!bedienbar||!passend||beschaeftigt||feedback()!=='idle'||wiederverbinden||kontextPrueft);
    for (const h of [karte,projektband]) {
      h.dataset.seqStatus=feedback(); h.dataset.seqGesture=String(draft.geste);
    }
    const busy=k=>{ const w=String(sichert); if (k.getAttribute('aria-busy')!==w) k.setAttribute('aria-busy',w); };
    busy(projektband);
    const a=aufnahme.zustand();
    for (const k of [laden,neu,erneut,liste,projektkopie]) k.disabled=!bedienbar||beschaeftigt||a.offen;
    projektkopie.disabled ||= !passend || !!fremd; neuKlang.disabled=projektkopie.disabled;
    projektwahl.sperren(laden.disabled); neuName.disabled=neu.disabled;
    // Geräte gibt es nur im globalen Sequenzer.
    kickBass.disabled=neu.disabled; kickBass.hidden=zielAdresse()!=='global'; startgruppe.global(zielAdresse()==='global');
    staende.sperren(projektkopie.disabled);
    // Nach fremdem Schreiben darf derselbe Projektstand neu gelesen werden,
    // während der beendete Aufnahmeentwurf erhalten bleibt.
    if (a.offen && !a.an && !a.pending && fremd) erneut.disabled=!bedienbar||beschaeftigt;
    // Nach einer fehlgeschlagenen Erstöffnung gibt es noch keinen Namen.
    // Trotzdem muss derselbe Startauftrag ausdrücklich wiederholbar sein.
    erneut.disabled ||= !info && !gemerkt(zielAdresse()) && autoZiel!==zielAdresse();
    laenge.disabled=!bedienbar||beschaeftigt||!passend||!!fremd||draft.entwurf||draft.geste||a.offen;
    sichtTakt.disabled=laenge.disabled;
    // Texte nur bei Änderung: Diese Zeilen laufen in jedem Bild, und ein neu
    // gesetztes `textContent` ersetzt den Textknoten auch bei gleichem Wort.
    const text=(k,t)=>{ if (k.textContent!==t) k.textContent=t; };
    text(aufnahmeknopf,a.an?'Aufnahme beenden':'Aufnehmen');
    if (aufnahmeknopf.getAttribute('aria-pressed')!==String(a.an)) aufnahmeknopf.setAttribute('aria-pressed',String(a.an));
    aufnahmeknopf.disabled=beschaeftigt||(!a.an&&(!musterBedienbar()||!spielend||!aufnahmePunkt));
    aufnahmeraster.disabled=a.offen||beschaeftigt;
    aufnahmesichern.hidden=aufnahmeweg.hidden=!a.offen;
    aufnahmesichern.disabled=a.an||a.pending>0||!a.noten||beschaeftigt||!bedienbar||!passend||!!fremd;
    aufnahmeweg.disabled=beschaeftigt;
    text(aufnahmestand,a.offen
      ? `${a.an?'Aufnahme läuft':'Entwurf'} · ${a.noten} Noten · ${a.gehalten} gehalten${a.pending?` · ${a.pending} Antworten offen`:''}${a.grund?` · ${a.grund}`:''}`
      : spielend && !aufnahmePunkt ? 'Musterkopf wird erwartet – einen Umlauf abwarten.'
        : 'Muster starten, dann Klaviatur aufnehmen · quantisiert, mehrstimmig.');
    for (const k of [kopieren,kopierziel,kopiermodus,abzweigen,musterwertung,musterwerten,leeren,verdoppeln,musterschutz,fassungsschutz]) k.disabled=!musterBedienbar();
    for (const k of freezeButtons) k.disabled=!musterBedienbar();
    for (const k of [kettenan,kettendazu,...kettenFelder]) k.disabled=!musterBedienbar();
    // 64 Glieder sind die Grenze der Kette. Der Knopf sagt es, statt
    // still zu verblassen; der Ausweg steht in jeder Zeile („Entfernen“).
    const ketteVoll=kettenglieder.length>=KETTE_MAX_GLIEDER;
    kettenhilfe.hidden=!ketteVoll;
    kettendazu.disabled ||= ketteVoll;
    const kettenWort=ketteVoll?`Kette voll (${KETTE_MAX_GLIEDER})`:'Muster hinzufügen';
    if (kettendazu.textContent!==kettenWort) {
      kettendazu.textContent=kettenWort;
      if (ketteVoll) kettendazu.setAttribute('aria-label',`Kette voll (${KETTE_MAX_GLIEDER}): zuerst ein Glied entfernen`);
      else kettendazu.removeAttribute('aria-label');
    }
    for (const h of [host,schrittrasterHost].filter(Boolean)) {
      const soll=!bedienbar||(beschaeftigt&&dokumentWechselt)||!passend||!!fremd||a.offen;
      if (h.inert!==soll) h.inert=soll;
      busy(h);
    }
    const schreibstand=schreibweg.zustand();
    if (karte.dataset.schreibstand!==schreibstand) karte.dataset.schreibstand=schreibstand;
    for (const r of rasterAnsichten) r.zeichneStatus?.();
    abschnitte?.zeichne();
    const teile=kartenteile();
    for (const teil of teile.alle) {
      const gesperrt=dokumentWechselt || a.offen && !teil.classList.contains('seq-spuren');
      if (!teil.classList.contains('seq-werkleiste')) { teil.inert=gesperrt; continue; }
      // `inert` erbt sich, darum stehen die Kinder einzeln; ein offener Aufnahmeentwurf sperrt weiter die ganze Leiste (er hält das Studio ohnehin
      // offen). Eine Kopfzeile: Projekt, Muster und Kette liegen darin und sperren sich selbst.
      const eins=teil.dataset.kopf==='eins', ganz=a.offen&&!eins;
      if (teil.inert!==ganz) teil.inert=ganz;
      for (const kind of teil.children) {
        const soll=!ganz && gesperrt && !kind.matches('#studio-tastenhilfe-knopf,.seq-projektklappe,.seq-musterleiste,.seq-kettenleiste,.seq-ansichten,.seq-projektstand-symbol');
        if (kind.inert!==soll) kind.inert=soll;
      }
    }
    // Vor der Übernahme gehört die Stimmenzahl dem laufenden Raster-Beat: Das
    // Projekt erführe von einer neuen Stimme nichts (klangSichern ruht), der
    // Zähler stünde auf fünf über vier Zeilen. Die beiden Knöpfe ruhen darum
    // sichtbar, bis „Start“ übernommen hat oder der Raster-Beat angehalten ist.
    const stimmenband=teile.stimmenband;
    if (stimmenband) {
      if (uebernahmeOffen) stimmenband.inert=true;
      if (stimmenband.dataset.ruht!==String(uebernahmeOffen)) stimmenband.dataset.ruht=String(uebernahmeOffen);
    }
    const rasterKlingt=rasterBeat();
    if (rasterStopp.hidden===rasterKlingt) rasterStopp.hidden=!rasterKlingt;
    rasterStopp.disabled=!bedienbar||beschaeftigt;
    if (transport) {
      // Im Lauf ist der Knopf nie gesperrt: Stopp geht immer.
      const laeuft=zeitlinieLaeuft();
      transport.disabled=seqTransportGesperrt({spielend:laeuft,verbunden:engineGrund!=='getrennt',bedienbar,beschaeftigt,passend,
        fremd:!!fremd,entwurf:draft.entwurf,geste:draft.geste,aufnahmeOffen:a.offen});
      const w=laeuft?null:weiterAnders();
      text(transportWort,laeuft?'Stopp':w?`Weiter ab Takt ${w.takt+1}`:'Start');
      if ((transport.dataset.weiter==='true')!==!!w) {
        transport.dataset.weiter=String(!!w); vonVorn.hidden=!w;
        if (!w) transport.removeAttribute('title');
      }
      if (w) {
        // Was die Leertaste jetzt tut, steht an der Taste. Ein Sperrgrund (`beschreiben`) geht vor.
        const s=startpunkt(), titel=`Leertaste: weiter ab Takt ${w.takt+1}`;
        if (!transport.disabled && transport.getAttribute('title')!==titel) transport.setAttribute('title',titel);
        // Im schmalen Fenster steht nur das Zeichen da, dann sagt es der Titel.
        const vorn=s===null?'Von vorn':`Ab ${seqStartpunktText(s)}`; text(vonVornWort,vorn);
        if (vonVorn.getAttribute('title')!==vorn) vonVorn.setAttribute('title',vorn);
        vonVorn.disabled=transport.disabled;
      }
      const bildName=laeuft?'halt':'spiel';
      if (transportSymbol && bildName!==transportBildName) { transportBildName=bildName; transportBild.replaceChildren(symbol(bildName,16)); }
      if (transport.getAttribute('aria-pressed')!==String(laeuft)) transport.setAttribute('aria-pressed',String(laeuft));
      transport.classList.toggle('knopf-aktiv',laeuft);
    }
    // Zuletzt, weil die Rückwege den Stand der Knöpfe oben lesen.
    zeichneSperre();
    zeichneKlangzustand();
  }
  /** `tat`: der Griff, den das Meldeband zu diesem Fehler anbietet (`neuLaden`), sonst keiner. */
  // Ein Satz aus Rack oder Rolle („2 Takte eingefügt · hier ohne Spur: Bass“) steht, bis man ihn gelesen hat. Die Quittung derselben
  // Tat kommt nach 0,4 s und sagt nur, dass gesichert ist: Sie wartet so lange.
  const NUR_STAND=/(^|· )(gesichert|sichert …|Wiedergabe wird vorbereitet …)$/;
  let satzBis=0, satzUhr=null;
  function satzZeigen(text) { zeigeStand(text); satzBis=jetzt()+(text.length>56?8000:4000); }
  function zeigeStand(text,fehler,tat=null) {
    if (fehler!==undefined) { statusFehler=fehler; statusTat=fehler?tat:null; }
    clearTimeout(satzUhr);
    const rest=satzBis-jetzt();
    if (!fehler && rest>0 && NUR_STAND.test(text)) { satzUhr=setTimeout(()=>{ satzBis=0; zeigeStand(text); },rest); return; }
    satzBis=0;
    const name=client.standInfo()?.name, roh=name&&text.startsWith(`${name} · `)?text.slice(name.length+3):text;
    meldung.textContent=fehler?klartext(roh):roh==='gesichert'?nachtragWort+roh:roh;
    if (fehler) insProtokoll(roh,meldung.textContent);
    const quelle=client.standInfo()?.varianteVon;
    if (quelle) meldung.textContent+=` · Variante · Favorit „${quelle}“ erhalten`;
    const verlust=client.verlaufVerlust?.();
    if (verlust) meldung.textContent+=` · ${verlust}`;
  }
  /** Was den Musterbereich gerade sperrt (`seq-sperre.js`), oder `null`. */
  function musterSperre() {
    const info=client.standInfo(),z=rasterStand(),ziel=zielAdresse();
    return seqSperre({bedienbar:engineBereit,grund:engineGrund,ziel,offen:ort,bereit,versucht:autoZiel===ziel,
      beschaeftigt:beschaeftigt||wiederverbinden||kontextPrueft,dokumentWechselt,fremd:!!fremd,konflikt:!!notenauswahl.offen?.(),
      nachladen:!!info?.nachladenNoetig,
      aufnahme:aufnahme.zustand(),pending:z.pending,geste:z.geste,entwurf:z.entwurf});
  }
  function musterBedienbar() { return !musterSperre(); }
  function versuch() {
    sperrVersuch=musterSperre()?.code??null;
    zeichneSteuerung();
  }
  function beschreiben(k,an,satz='') {
    if (an) { if (k.getAttribute('aria-describedby')!==SPERRGRUND_ID) k.setAttribute('aria-describedby',SPERRGRUND_ID); }
    else if (k.getAttribute('aria-describedby')===SPERRGRUND_ID) k.removeAttribute('aria-describedby');
    // Titel zusätzlich zur sichtbaren Zeile. Nur diese Sperrtitel gehören dem
    // Zeichner; beim Freigeben verschwinden sie wieder.
    if (satz) {
      if (k.getAttribute('title')!==satz) k.setAttribute('title',satz);
      k.dataset.seqSperrtitel='true';
    } else if (k.dataset.seqSperrtitel==='true') {
      k.removeAttribute('title');delete k.dataset.seqSperrtitel;
    }
  }
  /** Der Reiter „Pult“ steht über der Karte. */
  const pultReiter=()=>globalThis.document?.getElementById?.('ort-pult')??null;
  /** Welche Rückwege gerade gehen: Jeder ist ein Knopf, den das Studio schon
   * hat, und angeboten wird er nur, wenn dieser Knopf selbst frei ist. */
  function rueckwegeFrei() {
    // Während einer Aufnahme steht der Kopf auf `inert`: Ein Knopf darin ist
    // dann nicht frei, auch wenn er nicht `disabled` ist.
    const frei=k=>!!k && !k.hidden && !k.disabled && !k.closest?.('[inert]');
    return {konflikt:!!notenauswahl.offen?.(), neuLaden:frei(erneut), entwurfVerwerfen:frei(erneut),
      aufnahmeBeenden:aufnahme.zustand().an && frei(aufnahmeknopf),
      aufnahmeSichern:frei(aufnahmesichern), aufnahmeVerwerfen:frei(aufnahmeweg),
      deckSequenzer:frei(karte.querySelector('#seq-editor-aktivieren')), pult:frei(pultReiter())};
  }
  /** „Konflikt lösen“: klappt „Muster-Werkzeuge“ auf und legt den Fokus in die Konfliktwahl. */
  const konfliktWeg={click(){
    werkzeugklappe.open=true;
    const platte=werkzeugklappe.closest?.('.seq-kopfklappe-flaeche');
    if (platte?.hidden) platte.previousElementSibling?.click?.();
    const feld=werkzeugflaeche.querySelector?.('.seq-feldkonflikte');
    feld?.scrollIntoView?.({block:'nearest'});
    feld?.querySelector?.('select,button')?.focus?.();
  }};
  function rueckwegKnopf(tat) {
    return {konflikt:konfliktWeg, neuLaden:erneut, entwurfVerwerfen:erneut, aufnahmeBeenden:aufnahmeknopf,
      aufnahmeSichern:aufnahmesichern, aufnahmeVerwerfen:aufnahmeweg,
      deckSequenzer:karte.querySelector('#seq-editor-aktivieren'), pult:pultReiter()}[tat]??null;
  }
  // Ein Rückweg drückt den Knopf, den es ohnehin gibt: dieselben Hörer,
  // dieselben Wächter, kein zweiter Weg daneben.
  for (const k of sperrwege) k.addEventListener('click',()=>{ rueckwegKnopf(k.dataset.tat)?.click(); });
  /**
   * Die acht Musterknöpfe: gesperrt nur, solange die Sperrzeile steht. Eine kurze
   * Sperre (ein Notengriff wird gesichert) lässt sie hell — ein Klick darauf bringt
   * dann den Grund. Das alte Raster in index.js schreibt dieselben Knöpfe nur bei
   * geschlossenem Studio.
   */
  const platzSatz=new WeakMap();
  function zeichnePlaetze(sperre,sichtbar) {
    const zusatz=sichtbar?` · gesperrt: ${sperre.grund}`:'';
    for (const k of platzknoepfe()) {
      const nr=Number(k.dataset.platz);
      const stand=musterStand?` · ${musterStand.muster[nr]?.noten??0} Noten${nr===platz?' · wird bearbeitet':''}`:'';
      // Der Favoritenschutz gehört in dasselbe Label; eine zweite Zeile schriebe jedes Bild dagegen.
      const schutz=musterStand?.muster[nr]?.geschuetzt?' · geschützt':'';
      // Klang je Muster: das Merkmal setzt das Punktbild je Revision (unten); Rechtsklick öffnet das Menü.
      const klang=k.dataset?.eigenklang==='true'?' · eigener Klang':'', bpm=k.dataset?.eigentempo?` · ${k.dataset.eigentempo} BPM`:'';
      // Ein Platz, den es noch nicht gibt: Der Klick legt das Muster an. `data-fehlt` ist die Marke für das Bild der Kachel.
      const fehlt=String(!!musterStand && !musterStand.muster[nr]); if (k.dataset.fehlt!==fehlt) k.dataset.fehlt=fehlt;
      const label=fehlt==='true' ? `Neues Muster ${nr+1}${zusatz}` : `Muster ${nr+1}${schutz}${klang}${bpm}${stand}${zusatz}`;
      if (k.disabled!==sichtbar) k.disabled=sichtbar;
      if (k.getAttribute('aria-label')!==label) k.setAttribute('aria-label',label);
      beschreiben(k,sichtbar,seqSperrSatz(sperre));
      const satz=fehlt==='true' ? `Neues Muster ${nr+1} (${nr+1})\nLeer und so lang wie Muster ${platz+1}` : `Muster ${nr+1} (${nr+1})${bpm}\nStrg + Klick hängt es an die Kette, Rechtsklick zeigt Klang und Tempo`;
      if (kettenleiste && !sperre && (!k.getAttribute('title') || platzSatz.get(k)!==satz)) { k.setAttribute('title',satz); platzSatz.set(k,satz); }
    }
  }
  function zeichneSperre() {
    const sperre=musterSperre(), code=sperre?.code??null, t=jetzt();
    if (code!==sperrCode) {
      sperrCode=code; sperrSeit=t;
      if (sperrVersuch!==code) sperrVersuch=null;
    }
    const sichtbar=seqSperreSichtbar(sperre,{jetzt:t,seit:sperrSeit,versucht:sperrVersuch});
    // Lesbar auch ohne Bild: welche Sperre gilt, gezeigt oder (noch) nicht.
    if (karte.dataset.seqSperre!==(code??'')) karte.dataset.seqSperre=code??'';
    zeichnePlaetze(sperre,sichtbar);
    if (sperrzeile.hidden===sichtbar) sperrzeile.hidden=!sichtbar;
    const satz=sichtbar?seqSperrSatz(sperre):'';
    if (sperrgrund.textContent!==satz) sperrgrund.textContent=satz;
    const wege=sichtbar?seqSperrKnoepfe(sperre,rueckwegeFrei()):[];
    for (const [i,k] of sperrwege.entries()) {
      const weg=wege[i];
      if (k.hidden===!!weg) k.hidden=!weg;
      if (!weg) continue;
      if (k.textContent!==weg.text) k.textContent=weg.text;
      if (k.dataset.tat!==weg.tat) k.dataset.tat=weg.tat;
    }
    for (const k of [laden,neu,erneut,liste,laenge,kopieren,kopierziel,leeren,verdoppeln,kettenan,kettendazu,...kettenFelder,aufnahmeknopf,aufnahmeraster,aufnahmesichern,aufnahmeweg,transport]) {
      if (k) beschreiben(k,sichtbar && k.disabled,k.disabled?seqSperrSatz(sperre):'');
    }
    if (!sperre && kettenglieder.length>=KETTE_MAX_GLIEDER) {
      beschreiben(kettendazu,false,kettenhilfe.textContent);
      kettendazu.setAttribute('aria-describedby',kettenhilfe.id);
    } else if (kettendazu.getAttribute('aria-describedby')===kettenhilfe.id) {
      kettendazu.removeAttribute('aria-describedby');
    }
    if (!sperre && aufnahmeknopf.disabled) {
      beschreiben(aufnahmeknopf,false,aufnahmestand.textContent);
      aufnahmeknopf.setAttribute('aria-describedby',aufnahmestand.id);
    } else if (aufnahmeknopf.getAttribute('aria-describedby')===aufnahmestand.id) {
      aufnahmeknopf.removeAttribute('aria-describedby');
    }
  }
  /** Antwortet mit `true`, wenn der Griff gesichert ist. */
  function musterAendern(mutator,live=true) {
    if (!musterBedienbar()) return Promise.resolve();
    const musterplatz=platz, seq=ort;
    return starte(async()=>{
      await klangSichern();
      const vorher=client.standInfo();
      await sichern(()=>client.aendere(p=>mutator(p,seq,musterplatz)));
      if (live) await liveAktivieren();
      else {
        const nachher=client.standInfo();
        if (nachher.name===vorher.name && laufBindung?.revision===vorher.revision) {
          laufBindung={...laufBindung,revision:nachher.revision};
        }
        zeigeStand(`${nachher.name} · Bank gesichert · Wiedergabe unverändert`,null);
      }
      return true;
    });
  }
  async function metadatenSichern(mutator) {
    const vorher=client.standInfo();
    await sichern(()=>client.aendere(mutator));
    const danach=client.standInfo();
    if(danach.name===vorher.name && laufBindung?.revision===vorher.revision) laufBindung={...laufBindung,revision:danach.revision};
  }
  kopieren.addEventListener('click',()=>{
    if (!musterBedienbar()) return;
    if (kopierziel.value==='') {
      zeigeStand('Alle acht Muster sind belegt, und eine Kopie überschreibt nichts. Zuerst ein Muster leeren, dann kopieren.','error');
      zeichneSteuerung(); return;
    }
    void musterKopie(platz,Number(kopierziel.value),kopiermodus.value);
  });
  /**
   * Kopiert und geht mit: Danach steht die Kopie im Raster und lässt sich gleich ändern. Der Wechsel ist der eines
   * Klicks auf die Kachel: im Lauf an derselben Stelle, bei laufender Kette nur in der Ansicht.
   */
  async function musterKopie(von,ziel,modus) {
    const seq=ort,name=client.standInfo()?.name,hier=platz;
    const kopiert=await musterAendern((p,adresse)=>{
      // Der Stand der Datei entscheidet, nicht das Auswahlfeld.
      if (!seqFreiePlaetze(p,adresse,von,modus).includes(ziel)) throw Error(`Muster ${ziel+1} ist inzwischen belegt. Nichts kopiert.`);
      return seqMusterKopieren(p,adresse,von,ziel,modus);
    });
    if (!kopiert || ort!==seq || client.standInfo()?.name!==name || platz!==hier) return;
    const m=seqBesitzer(client.roh().projekt,ort).muster; kamVon.set(m[ziel].id,m[von].id);
    nachKopie?.();
    await waehlePlatz(ziel);
  }
  /**
   * Woher ein leeres Muster seine Vorlage holt: aus dem zuletzt bearbeiteten Muster mit Noten, sonst aus dem nächsten
   * davor. `{nr, tat}` oder null, wenn dieses Muster Noten hat, geschützt ist oder es nirgends welche gibt.
   */
  let zuletztVoll=null;
  function vorlageHierher() {
    if (!bereit) return null;
    const projekt=schreibweg.projekt() ?? client.roh()?.projekt; if (!projekt) return null;
    const muster=seqBesitzer(projekt,ort).muster.slice(0,8), voll=nr=>nr!==platz && muster[nr]?.notes.length>0;
    if (!muster[platz] || muster[platz].notes.length) return null;
    let von=muster.findIndex(m=>m.id===zuletztVoll);
    for (let i=1; !voll(von) && i<=muster.length; i++) von=(platz-i+muster.length)%muster.length;
    if (!voll(von) || !seqFreiePlaetze(projekt,ort,von).includes(platz)) return null;
    return {nr:von+1,tat:()=>{ const ziel=platz; void musterKopie(von,ziel,'vollstaendig'); },
      rolle:()=>{ const s=client.roh(); return s ? seqQuelle(s,von).rolle : null; }};
  }
  /** Der Klang je Muster gilt im globalen Sequenzer für Stücke mit Geräten; sonst bleibt nur das Verdoppeln. */
  function klangSchalter(s,muster) {
    if (s.adresse!=='global') return null;
    const wahl=musterKlangWahl(s.projekt,muster); return wahl.gesperrt?null:wahl;
  }
  abzweigen.addEventListener('click',()=>{
    if(!musterBedienbar())return;
    const nr=platz;
    const wahl=klangSchalter({projekt:schreibweg.projekt?.()??client.roh().projekt,adresse:ort},seqBesitzer(client.roh().projekt,ort).muster[nr].id);
    // Dieselbe Tat wie im Klangmenü der Kachel: ein Rückgängig-Schritt, keine neuen Spuren.
    if (wahl) {
      void schreibweg.tat(wahl.schalter).then(()=>zeigeStand(wahl.eigen?`Muster ${nr+1} spielt den Grundklang`:`Muster ${nr+1} hat einen eigenen Klang`),
        e=>zeigeStand(e.message,'error'));
      return;
    }
    void werkzeugTat(starte(async()=>{
      await klangSichern();
      await sichern(()=>client.aendere(p=>seqKlangAbzweigen(p,ort,nr)));
      await liveAktivieren(true);
      const s=client.roh(),o=seqBesitzer(s.projekt,ort),track=seqKlangSpuren(s.projekt,ort,o.muster[nr])[0];
      waehleStimme(o.spuren.findIndex(t=>t.id===track.id));
    }));
  });
  musterwerten.addEventListener('click',()=>{
    const rating=Number(musterwertung.value),s=client.roh(),id=seqBesitzer(s.projekt,ort).muster[platz].id;
    void werkzeugTat(starte(async()=>{await klangSichern();await metadatenSichern(p=>seqMusterBewerten(p,id,rating));}));
  });
  leeren.addEventListener('click',()=>musterAendern(seqMusterLeeren));
  verdoppeln.addEventListener('click',()=>musterAendern(seqMusterVerdoppeln));
  function schutzSetzen(fassung) {
    musterAendern((p,seq,nr)=>{
      p.extensions??={};
      const alt=p.extensions.favoriteProtection??{},id=seqBesitzer(p,seq).muster[nr].id;
      const ids=new Set(alt.patternIds??[]);
      if (!fassung) { if (ids.has(id)) ids.delete(id); else ids.add(id); }
      p.extensions.favoriteProtection={project:fassung?!alt.project:!!alt.project,patternIds:[...ids]};
    });
  }
  musterschutz.addEventListener('click',()=>schutzSetzen(false));
  fassungsschutz.addEventListener('click',()=>schutzSetzen(true));
  function ketteSchreiben(glieder,an=kettenan.checked) {
    const seq=ort;
    musterAendern(p=>seqKetteSetzen(p,seq,glieder,an&&glieder.length>0));
  }
  kettenan.addEventListener('change',()=>ketteSchreiben(kettenglieder.length?kettenglieder:[{platz,wiederholungen:1}]));
  kettendazu.addEventListener('click',()=>ketteSchreiben([...kettenglieder,{platz,wiederholungen:1}]));
  aufnahmeknopf.addEventListener('click',()=>{
    try {
      if (aufnahme.zustand().an) aufnahme.beenden(jetzt());
      else {
        if (!musterBedienbar() || feedback()!=='idle') throw Error('Zuerst alle Projektgriffe sichern.');
        const s=client.roh(),o=seqBesitzer(s.projekt,s.adresse),m=o.muster[platz];
        if (!spielend || liveProjekt!==s.name || laufBindung?.revision!==s.revision
            || laufBindung?.muster!==m.id || o.zustand.chainEnabled) throw Error('Zum Aufnehmen ein einzelnes Muster starten; eine Kette zuerst ausschalten.');
        if (rasterAufnahmeAn) throw Error('Die freie Rasteraufnahme zuerst ausschalten.');
        if (!aufnahmePunkt || aufnahmePunktZeit===null || jetzt()-aufnahmePunktZeit>500 || (m.length.subTick??0)!==0) {
          throw Error('Einen frischen Musterkopf und eine ganze Musterlänge in Ticks abwarten.');
        }
        aufnahme.starten({adresse:ort,projekt:s.name,muster:m.id,sessionId:sitzung(),
          ppq:s.projekt.ppq,bpm:tempoVon(m.id),laenge:m.length.tick,raster:aufnahmeraster.value,
          streamEpoche:laufBindung.streamEpoche,zeitlinienEpoche:laufBindung.zeitlinienEpoche,
          spuren:o.spuren.map(s=>s.id)},aufnahmePunkt,aufnahmePunktZeit,liveAnzeige.hoerzeit(aufnahmePunkt,aufnahmePunktZeit));
        clearTimeout(timer);timer=null;
      }
    } catch(e) {zeigeStand(e.message);}
    zeichneSteuerung();
  });
  aufnahmeweg.addEventListener('click',()=>{aufnahme.leeren();zeigeStand('Aufnahme verworfen.',null);zeichneSteuerung();planKlangSichern();});
  aufnahmesichern.addEventListener('click',()=>{
    if (aufnahmesichern.disabled) return;
    starte(async()=>{
      const {wahl,noten}=aufnahme.entwurf(),s=client.standInfo();
      if (s.name!==wahl.projekt || s.adresse!==wahl.adresse) throw Error('Das Aufnahmedokument ist nicht mehr geöffnet. Entwurf erhalten.');
      try {await sichern(()=>client.aendere(p=>seqFreieNotenAnhaengen(p,wahl.adresse,wahl.muster,noten)));}
      catch(e) {
        // PUT kann bestätigt sein, während das folgende GET scheitert.
        // Diese Aufnahme ist dann geschrieben und darf nicht doppelt hinein.
        if (client.standInfo()?.nachladenNoetig && client.standInfo().revision!==s.revision) aufnahme.leeren();
        throw e;
      }
      aufnahme.leeren();await liveAktivieren();
    },{ausAufnahme:true});
  });
  function planKlangSichern() { planeKlang(KLANG_WARTEN_MS); }
  function planeKlang(warten) {
    clearTimeout(timer);
    if(wiederverbinden||kontextPrueft)return;
    if (aufnahme.zustand().offen) return;
    if (uebernahmeOffen) return;
    if (klangVersion===klangGesichert && tempo===null) return;
    if (klangFehler && klangFehler.version===klangVersion && tempo===null) return;
    timer=setTimeout(()=>{
      timer=null;
      // Mitten im Zug geschieht nichts; das Loslassen plant neu.
      if (reglerGriff) return;
      // Solange er nicht weiß, dass er den Stand davor sieht, räumt keine Autosicherung die beschädigte Datei
      // beiseite: „Verstanden“ plant neu, ein eigener Griff nimmt den Klang mit.
      if (client.aeltererStand()?.unberuehrt) return;
      if (klangVersion===klangGesichert && tempo===null) return;
      // Läuft gerade etwas anderes, kommt die Sicherung später, mit doppelter Wartezeit.
      if (!bereit || !bedienbar || ort!==zielAdresse() || fremd || rasterStand().entwurf || rasterStand().geste
          || beschaeftigt) { planeKlang(Math.min(warten*2,KLANG_WARTEN_HOECHSTENS_MS)); return; }
      starte(async()=>{
        // Ein Klangregler wirkt über seinen eigenen Befehl sofort; die Datei folgt der
        // Engine, nicht umgekehrt. Im Lauf wird der Plan dafür nicht ersetzt (ein Ersatz
        // bricht klingende Stimmen ab) — die Laufbindung zieht nur auf die neue
        // Dateirevision nach.
        const nurKlang=spielend && tempo===null, vorher=client.standInfo();
        await klangSichern();
        if (!nurKlang) { await liveAktivieren(); return; }
        // Gescheitert: Der Satz steht in der Zustandszeile, nicht „gesichert“.
        if (klangFehler) return;
        const s=client.standInfo();
        if (s.name!==vorher?.name) { await liveAktivieren(); return; }
        if (laufBindung?.revision===vorher?.revision) laufBindung={...laufBindung,revision:s.revision};
        zeigeStand(`${s.name} · gesichert`,null);
      });
    },warten);
  }
  /** Sichert Klang und Tempo und wirft, wenn es nicht geht. Den Fehler selbst wollen nur Start und „Erneut“ sehen;
   * jeder andere Griff ruft `klangSichern`. Das Tempo wird auch gesichert, wenn der Klang scheitert. */
  async function klangSichernStreng() {
    clearTimeout(timer); timer=null;
    if (!bereit) return;
    // Vor der Übernahme gehören die Regler dem laufenden Raster-Beat, nicht
    // diesem Projekt: Sein Klang ist noch nicht in der Engine, ein Spiegeln
    // schriebe den fremden Klang in die Datei.
    if (uebernahmeOffen) return;
    let fehler=null;
    const davor=client.standInfo()?.revision;
    if (klangVersion!==klangGesichert) {
      const version=klangVersion;
      try { await sichern(()=>client.klangUebernehmen(null,{aufProbe,nurAn:()=>ort==='global' && stimmenLive.wartet()})); klangGesichert=version; klangFehler=null; }
      catch(e) { fehler=e; }
    }
    if (tempo!==null) {
      const eingabe=tempo, satz=eingabeSatz(client.roh()?.projekt,ort,eingabe);
      if (satz) { tempo=null; tagebuchBald(); throw Error(satz); }
      // Die Kick des Startstücks geht mit dem Grundtempo: Ihr Klang gehört allen Mustern.
      await sichern(()=>client.aendere((p,o)=>{tempoStellen(p,o.adresse,eingabe); if (o.adresse==='global' && eingabe.muster===null) fundamentStellen(p,eingabe.bpm);}));
      if (tempo===eingabe) tempo=null;
      tagebuchBald();
    }
    const danach=client.standInfo()?.revision;
    if (danach!==davor) {
      klangFolge.set(davor,danach);
      if (klangFolge.size>64) klangFolge.delete(klangFolge.keys().next().value);
    }
    if (fehler) throw fehler;
  }
  /**
   * Sichert Klang und Tempo, ohne je einen Griff aufzuhalten: Scheitert es, wird daraus der eigene Zustand
   * `klangFehler` mit Satz und Griff, und der Griff läuft weiter.
   */
  async function klangSichern() {
    try { await klangSichernStreng(); }
    catch(e) {
      if (e?.konflikt) throw e;
      klangFehlerSetzen(e);
      zeigeStand(`${client.standInfo()?.name??''} · Klang nicht gesichert`);
      zeichneSteuerung();
    }
  }
  /** `abTakt`: nur „Start“ am Startpunkt nennt es; läuft der Plan schon, nennt `mitLaufstelle` die Stelle. */
  /** `sofort`: eine Musterwahl. Der Befehl überholt die Schreibreihe; er trägt die Wahl selbst. */
  /**
   * `takte`: Der neue Plan wartet auf die nächste volle Zahl von Takten und beginnt dort von vorn; 0 heißt sofort an
   * derselben Stelle.
   */
  async function liveAktivieren(klangLaden=false, spielen=null, abTakt=null, sofort=false, {sprung=false,takte=0}={}) {
    const s=client.standInfo();
    // Dasselbe gilt, wenn das alte Raster erst anläuft, während das Studio schon offen
    // ist (Pult oder MCP: seqStart) — dann hat `oeffnen` nichts davon gesehen, und die
    // Übernahme ist nicht offen. Der Klang des Projekts ist in dieser Lage schon in
    // der Engine: Nur der Plan wartet, bis „Start“ oder das Ende des Raster-Beats ihn
    // holt.
    const rasterKlingt=rasterLaeuft && !spielend;
    if (uebernahmeOffen || rasterKlingt) {
      // Ohne ausdrücklichen Start bleibt die Engine beim Raster-Beat. Der Hinweis auf den Raster-Beat
      // steht im Meldeband, nicht hinter „gesichert ·“.
      if (spielen!==true && rasterLaeuft) { zeigeStand(`${s.name} · gesichert`,null); return true; }
      // Start (oder das Raster ist von selbst zu Ende): Jetzt erst hält das
      // Raster an, und der Klang des Projekts kommt in die Engine.
      if (rasterLaeuft) await befehlWarten({...seqStop(neueId()),seqDeck:s.adresse==='global'?null:s.adresse},'ok');
      if (uebernahmeOffen) { uebernahmeOffen=false; klangLaden=true; klangGesichert=klangVersion; }
      spielen??=false;
    }
    // Klingt gerade ein Vorschlag, plant nach einem Schreiben er neu und nicht die Datei: Der Ablauf liest den neuen Stand. Braucht der seinen
    // Klang neu geladen, geht das nur mit der Datei.
    const vorschlag=spielen===null && !sofort && vorschlagHaelt();
    // Eine Musterwahl geht ohne ein Wort: Ihr Bild ist die Kachel, und der Befehl ist hinaus, bevor hier jemand zeichnet.
    if (!sofort) { liveWartet=true; zeigeStand('Noten gesichert · Wiedergabe wird vorbereitet …'); zeichneSteuerung(); }
    try {
      // Nach jedem Sichern plant auch der Folger der Engine neu. Überholt er diesen Auftrag, bleibt der Klang unverändert
      // (`verworfen`): Der Effekt oder das Gerät, das eben dazukam, wäre gesichert, aber nicht zu hören.
      if (vorschlag) schreibweg.neuGelesen();
      if (!vorschlag || klangLaden) for (let versuch=0;;versuch++) try {
        if (klangLaden) stimmenLive.vergiss();
        if (klangLaden || spielen!==null || sofort) await aktivierung(s.name,mitLaufstelle({
          seqDeck:s.adresse==='global'?null:s.adresse,klangLaden,spielen:spielen??spielend,
          ...(abTakt===null?{}:{abTakt}),...(takte?{wechselTakte:takte}:{}),
        },sprung));
        else await client.aktiviere();
        break;
      } catch(e) {
        if (e?.code!=='verworfen' || versuch>=4 || client.standInfo()?.name!==s.name) throw e;
        await new Promise(r=>setTimeout(r,40<<versuch));
      }
      // Fiel beim Sichern eine eigene Änderung weg, bleibt das der Satz der Zeile. Ein offener Klangfehler steht dabei:
      // „gesichert“ allein hieße, auch der Klang sei in der Datei.
      zeigeStand(schreibweg.zustand()==='konflikt'?`${s.name} · ${schreibweg.satz()} · eigene Änderung dort verworfen`
        :`${s.name} · ${klangFehler?'Klang nicht gesichert':'gesichert'}`,null);
      aktivFehler=null;
      return true;
    } catch(e) {
      // Der Fehler steht im Meldeband, der Stand sagt nur, dass die Wiedergabe nicht folgt.
      zeigeStand(`${s.name} · Wiedergabe nicht aktualisiert`,'error');
      // Ein eigener Zustand, den „gesichert“ nicht überschreibt: Er bleibt, bis eine Aktivierung gelingt.
      aktivFehler={satz:`Wiedergabe spielt den alten Stand — ${klartext(e.message)}`,tat:'aktivieren'};
      insProtokoll(e.message,aktivFehler.satz);
      return false;
    } finally { liveWartet=false; zeichneSteuerung(); }
  }
  async function arbeit(tat,{ausRaster=null,ausAufnahme=false,entwurfVerwerfen=false,dokumentWechsel=false}={}) {
    if (aufnahme.zustand().offen && !ausAufnahme) throw Error('Aufnahme zuerst sichern oder verwerfen.');
    if (beschaeftigt) { zeigeStand('Ein Projektauftrag läuft noch.'); throw Error(meldung.textContent); }
    const draft=rasterStand(ausRaster);
    if (draft.geste || ((draft.pending || draft.entwurf) && !entwurfVerwerfen)) {
      zeigeStand('Notenentwurf erhalten. Zum Verwerfen „Neu laden“ wählen.');
      throw Error(meldung.textContent);
    }
    beschaeftigt=true; dokumentWechselt=dokumentWechsel; statusFehler=null; zeichneSteuerung();
    let erfolgreich=false, fertig;
    laufenderAuftrag=new Promise(weiter=>{fertig=weiter;});
    try { const ergebnis=await tat(); erfolgreich=true; return ergebnis; }
    catch(e) {
      const s=client.standInfo();
      // Fremd ist der Stand nur nach einer echten CAS-Absage (`konflikt`). Ein 409 des
      // Spiegels `/seq-projekt` ist eine Absage der Engine.
      if (e.konflikt) fremd=e.daten?.revision||true;
      zeigeStand(s?.nachladenNoetig?`${s.name} · Neu laden nötig — ${e.message}`:e.message,e.konflikt?'conflict':'error',
        e.konflikt||s?.nachladenNoetig?'neuLaden':null);
      throw e;
    } finally {
      beschaeftigt=false; dokumentWechselt=false; laufenderAuftrag=null; fertig();
      const zurSpur=spurZiel; spurHalt=null; spurZiel=-1;
      if (zurSpur>=0 && zurSpur!==stimme() && darfWechseln({still:true})) waehleStimme(zurSpur);
      // Ein HTTP-Fehler lässt Entwurf und Quellrevision im Renderer stehen.
      if (erfolgreich && bereit && !ausRaster) binden(true);
      // Auch nach einem gescheiterten Auftrag: Ein offener Klang bleibt sonst liegen. Ein gescheitertes Klangsichern
      // selbst versucht es erst nach einer neuen Änderung (`klangFehler.version`), es läuft nicht im Kreis.
      zeichneSteuerung(); planKlangSichern();
      wahlNachholen();
      klangLadenNachholen();
    }
  }
  /** Wartet auf den laufenden Auftrag, meist die Klangsicherung nach einem Reglerzug. Nie aus einem Auftrag heraus
   * rufen (er wartete auf sich selbst); ein Dokumentwechsel wird nicht abgewartet, danach gilt ein anderes Projekt. */
  const wartbar=()=>beschaeftigt && !dokumentWechselt && laufenderAuftrag;
  async function wennFrei() { while (wartbar()) await laufenderAuftrag; }
  /**
   * Wie `arbeit`, aber hinter dem laufenden Auftrag statt mit „läuft noch“ verloren. Warten mehrere, kommen sie
   * nacheinander: Zwischen dem letzten Warten und `arbeit` liegt kein weiterer Schritt.
   */
  async function arbeitWennFrei(tat,optionen) {
    while (wartbar()) await laufenderAuftrag;
    return arbeit(tat,optionen);
  }
  function wahlNachholen() {
    const w=wahlWunsch; wahlWunsch=null;
    if (w && w.ort===ort && w.name===client.standInfo()?.name) void waehlePlatz(w.nr,w.inKette,w.amDeck).catch(()=>{});
  }
  /** Holt die offene Übernahme nach: Klang und Plan des Projekts kommen in die Engine, angehalten. */
  async function uebernehmen() {
    const verloren=klangVerloren; klangVerloren=false;
    if (await liveAktivieren(true,false) && verloren) {
      zeigeStand(`${client.standInfo().name} · Klang der Datei geladen · der letzte Klanggriff vor der Unterbrechung war nicht gesichert`,null);
    }
  }
  /**
   * Strg + S: Das Studio sichert von selbst; die Taste holt, was noch wartet (Noten unterwegs, Klang, Tempo), und sagt es.
   * Scheitert etwas davon, bleibt dessen eigener Satz stehen.
   */
  async function jetztSichern() {
    if (!bereit) return;
    if (aufnahme.zustand().offen) { zeigeStand('Aufnahme zuerst sichern oder verwerfen.'); return; }
    await arbeitWennFrei(async()=>{
      await schreibweg.fertig(); await klangSichern();
      if (!klangFehler && !statusFehler) zeigeStand(`Gesichert: ${client.standInfo()?.name??''}`,null);
    }).catch(()=>{});
  }
  /**
   * „Neu laden“ im Meldeband: erst sichern, dann laden. Klanggriffe (Rack, EQ und Filter im Mixer) stehen nicht im Tagebuch und
   * wären sonst weg. Geht das Sichern nicht, antwortet die Engine nicht oder ist eine Aufnahme offen, bleibt die Seite mit dem
   * Grund stehen.
   */
  let neuladenAbgesagt=-Infinity;
  async function seiteNeuLaden() {
    if (bedienbar && bereit) {
      const trotzdem=jetzt()-neuladenAbgesagt<15000;
      const fertig=await Promise.race([jetztSichern().then(()=>true),
        new Promise(weiter=>setTimeout(()=>weiter(false),trotzdem?1000:4000))]);
      if (!trotzdem && (!fertig || klangFehler || statusFehler || aufnahme.zustand().offen)) {
        neuladenAbgesagt=jetzt();
        if (!fertig) zeigeStand('Das Sichern dauert noch. Ein zweiter Druck lädt trotzdem neu.');
        return;
      }
    }
    globalThis.location?.reload();
  }
  /** Startet einen Auftrag; das Versprechen erfüllt sich auch bei Fehlschlag
   * (der Satz steht dann in der Projektzeile) — wer wartet, wartet aufs Ende. */
  function starte(tat,optionen) { return arbeit(tat,optionen).catch(()=>{}); }
  let verlaufBasis=null;
  async function projektVerlauf(tat) {
    verlaufBasis=null; spurHalt??=spurFolge;
    // Erst was der Schreibweg noch trägt: Zurück nimmt den letzten Griff, nicht den davor.
    await schreibweg.fertig();
    const {zustand:davor,muster:warDa}=seqBesitzer(client.roh().projekt,client.roh().adresse);
    // Ohne Sperre während des Lesens: Der Stand davor bleibt gebunden, bis der neue gelesen ist. Im selben Zug gilt die
    // laufende Zeitlinie für die neue Revision weiter, bis die Engine neu geplant hat (Folger, `folgen`).
    let absage=null;
    try {
      await sichern(()=>client.verlauf(tat,{beiNeuemStand:r=>{laufBindung=laufBindungNachKlangTat(laufBindung,r);},
        nachgelesen:p=>{verlaufBasis=p;}}));
    } catch(e) { if (!verlaufBasis) throw e; absage=e; }
    // Hier und nur hier: Die Aufrufer melden es nicht noch einmal.
    schreibweg.neuGelesen?.();
    if (absage) throw absage;
    let s=client.roh(),o=seqBesitzer(s.projekt,s.adresse);
    // Nahm der Schritt das eben angelegte Muster weg, wählt die Engine das erste. Klang das neue schon, klingt auch das
    // alte wieder, wie nach einem Klick auf seine Kachel.
    const da=id=>o.muster.some(m=>m.id===id),weg=davor.selectedPatternId,her=kamVon.get(weg),klang=davor.playingPatternId===weg;
    // Der Sprung zu einem gehörten Moment (`standHolen`) trägt sein Muster selbst, und das Zurück danach das von davor: Was er
    // wiederbrachte, legte kein Klick an.
    const sprung=typeof tat!=='string';
    if (sprung) for (const m of o.muster) if (!warDa.some(x=>x.id===m.id)) kamVon.delete(m.id);
    const heim=!sprung && !!her && !da(weg) && da(her);
    if (heim) {
      client.musterWahl({gewaehlt:her,spielt:klang?her:o.zustand.playingPatternId}); nurGezeigt=null;
      s=client.roh(); o=seqBesitzer(s.projekt,s.adresse);
    }
    platz=Math.max(0,o.muster.findIndex(m=>m.id===o.zustand.selectedPatternId));
    spurZiel=spurNummer(spurHalt,o.spuren);
    if (heim) wahlSichern(klang && spielend && liveProjekt===s.name ? await liveAktivieren(false,null,null,true) : true);
  }
  // Schreibt ein Agent oder ein zweites Fenster, zieht das Bild sofort nach, außer etwas liegt in der Hand: Dann kommt es beim
  // Loslassen. `verlaufDavor` ist der Verlauf vor dem ersten Schreiben, das noch nicht gelesen ist.
  let verlaufDavor=null;
  const nachlesen=erstelleNachlesen({warte:(fn,ms)=>setTimeout(fn,ms),lies:fremdesHolen,frei:()=>{
    const z=rasterStand();
    return bereit && ort===zielAdresse() && !beschaeftigt && !sichert && !reglerGriff && !fremd && !wiederverbinden && !kontextPrueft
      && !z.geste && !z.pending && !z.entwurf && !aufnahme.zustand().offen && !schreibweg.ausstehend() && klangVersion===klangGesichert && tempo===null;
  }});
  /** Holt den fremden Stand und zeigt ihn: Muster, Spur, gewählte Takte und Rollstand bleiben. Was klingt, plant die Engine selbst neu. */
  async function fremdesHolen() {
    const vorher=client.roh(),folge=spurFolge,nr=stimme(),spuren=p=>seqBesitzer(p,ort).spuren.map(t=>t.id).join();
    await client.reihe(()=>client.nachLesen());
    const s=client.roh(); if (s?.name!==vorher.name || s.adresse!==ort) return;
    // Das Muster, das jetzt gezeigt ist: Er kann während des Lesens eine andere Kachel angeklickt haben.
    const muster=seqBesitzer(vorher.projekt,ort).muster[platz]?.id;
    laufBindung=laufBindungNachKlangTat(laufBindung,{vorher:vorher.revision,nachher:s.revision});
    const o=seqBesitzer(s.projekt,ort),da=o.muster.findIndex(m=>m.id===muster),zurSpur=spurNummer(folge,o.spuren);
    platz=Math.max(0,da>=0?da:o.muster.findIndex(m=>m.id===o.zustand.selectedPatternId));
    if (zurSpur>=0 && zurSpur!==nr && stimme()===nr && darfWechseln({still:true})) waehleStimme(zurSpur);
    schreibweg.neuGelesen();
    if (ort==='global' && spuren(vorher.projekt)!==spuren(s.projekt)) klangHolen(vorher.projekt);
    const satz=fremderSatz(verlaufDavor,s.verlauf);
    if (!satz.startsWith(AGENT)) satzZeigen(satz);
    else { agentMeldung.setze(satz); if (!statusFehler) zeigeStand('gesichert'); }
    zeichneSteuerung();
  }
  /**
   * Kette und Mix, das Clubfilter darin, trägt die Engine nach jedem Schreiben selbst nach. Für die Frage, ob ein Schritt den
   * Klang änderte, zählt an ihnen darum nur der Stand von jetzt.
   */
  const FOLGERFELDER=new Set(['chain','chainEnabled','mix']);
  function mitFolgerfeldernVon(vorher,jetzt) {
    const alt=vorher?.globalSequencer?.state,neu=jetzt?.globalSequencer?.state; if (!alt || !neu) return vorher;
    const felder=[...new Set([...Object.keys(neu),...Object.keys(alt)])].map(k=>[k,(FOLGERFELDER.has(k)?neu:alt)[k]]).filter(([,w])=>w!==undefined);
    return {...vorher,globalSequencer:{...vorher.globalSequencer,state:Object.fromEntries(felder)}};
  }
  /** Die Wiedergabe nach Zurück und Vor. */
  async function nachVerlaufLive(vorherProjekt) {
    vorherProjekt=mitFolgerfeldernVon(verlaufBasis??vorherProjekt,client.roh()?.projekt); verlaufBasis=null;
    const s=client.roh();
    const klangGleich=!!vorherProjekt && !!s?.projekt && klangSchluessel(vorherProjekt)===klangSchluessel(s.projekt);
    if (folgtHier()) {
      if (klangGleich) return true;
      // Nahm der Schritt nur die Spur einer Kachel weg oder brachte er sie wieder, stolpert auch dabei nichts.
      if (vorherProjekt && stimmenLive.wechsle(vorherProjekt,s.projekt)) { klangLadenOffen='global'; return true; }
    }
    return liveAktivieren(!klangGleich);
  }
  let spurpegel=null;
  // Die Fahrten des gezeigten Musters für die Bahnen unter der Rolle und im Dock: Lesen aus der Sicht des
  // Schreibwegs, jede Geste eine Tat. `musterMerk` hält die Musterliste je Stand, weil der Lichtpunkt je Bild fragt.
  let musterMerk=null;
  function fahrtMuster() {
    const s=client.roh(); if (!s || !bereit) return [];
    if (musterMerk?.s!==s) musterMerk={s,liste:seqBesitzer(s.projekt,s.adresse).muster.map((m,i)=>({id:m.id,nr:i+1,laenge:Number(m.length?.tick)||0}))};
    return musterMerk.liste;
  }
  const fahrtQuelle={
    projekt:()=>bereit?schreibweg.projekt():null, muster:fahrtMuster, musterId:()=>fahrtMuster()[platz]?.id??null,
    laenge:()=>fahrtMuster()[platz]?.laenge??0, ppq:()=>client.roh()?.projekt?.ppq??960, spur:()=>quelleMerk?.track??null,
    ort:{aktuell:()=>ortStand.aktuell(),abonniere:fn=>ortStand.abonniere(fn)}, kette:()=>ketteJetzt,
    bereit:()=>musterBedienbar(), schreibe:(rumpf,lokal)=>schreibweg.tat(rumpf,lokal), abonniere:fn=>schreibweg.abonniere(()=>fn()),
    adresse:()=>ort, dokument:lokal=>schreibweg.dokument(lokal),
    // Fürs Klangbild (`fahrt-vorausbild.js`): der gesicherte Stand, und wie viel noch zu ihm unterwegs ist.
    stand:()=>client.standInfo(), offen:()=>schreibweg.ausstehend(),
    melde:satz=>zeigeStand(satz,null), gezeigt:()=>fahrtRegler.gezeigt(), zeige:id=>fahrtZeigen(id),
    anzahl() { const p=client.roh()?.projekt; return p?.patterns?.find(m=>m.id===this.musterId())?.automationIds?.length??0; },
  };
  function rasterBauen(baue,h) {
    let renderer;
    const speichern=(tat,klangLaden=false)=>arbeit(async()=>{
      await klangSichern(); await tat(); await liveAktivieren(klangLaden);
      // Der Auftraggeber übernimmt die Quelle aus der Promise. Die andere
      // Ansicht erhält sie im nächsten vorhandenen Zeichenframe.
      gebunden=null; return quelle();
    },{ausRaster:renderer});
    // Zurück und Vor aus Rack und Piano Roll wie über die Werkleiste: ohne Sperre beim Lesen, ohne zweite Planung.
    const verlaufSpeichern=tat=>arbeit(async()=>{
      await klangSichern(); const vorher=client.roh()?.projekt;
      await projektVerlauf(tat); await nachVerlaufLive(vorher);
      gebunden=null; return quelle();
    },{ausRaster:renderer});
    renderer=baue(h,{
      // Ein Schalter für beide Ansichten: Rack und Piano Roll fragen dieselbe Wahl. Der
      // Startpunkt kommt aus beiden Ansichten an dieselbe Stelle.
      vorhoeren,waehleStimme:h===schrittrasterHost?spurImRaster:waehleStimme,oeffnePianoRoll:rolleOeffnen,mitlaufen,startpunktSetzen,kreis,laengeSetzen:musterTakte,schreibstatus:()=>sichert,melde:satzZeigen,
      auftragsphase:()=>sichert?'saving':liveWartet?'activating':beschaeftigt?'working':null,
      // Kein `arbeit`, kein Warten auf HTTP: Die Teiländerung geht in den Schreibweg, die Rückgabe ist schon die neue
      // Sicht. Sichern, Quittung und Rückfall-Aktivierung laufen dahinter.
      async aendern(rolle,q=null) {
        const s=client.roh();
        if (!s || !bereit || s.nachladenNoetig) throw Error('Zuerst ein Sequenzerprojekt öffnen.');
        const musterId=q?.muster?.id ?? rolle.seqMusterId;
        if (rolle.seqProjektId!==s.projekt.id || rolle.seqMusterId!==musterId || rolle.ppq!==s.projekt.ppq) {
          throw Error('Die Notenquelle wurde inzwischen geändert. Projekt neu laden; die eigenen Noten bleiben erhalten.');
        }
        const teil=notenTeilAusRolle(rolle,q?.muster?.notes ?? schreibweg.noten(musterId));
        const erlaubt=new Set(seqBesitzer(s.projekt,s.adresse).spuren.map(spur=>spur.id));
        if (teil.setzen.some(n=>!erlaubt.has(n.trackId))) throw Error('Eine Note gehört zu einem anderen Sequenzer.');
        schreibweg.aendereNoten({ziel:q?.ziel ?? {muster:musterId},...teil});
        return quelle();
      },
      verlauf:tat=>verlaufSpeichern(tat),
      geraete:geraeteFuerRack, fahrten:fahrtQuelle,
      klangHinweise:trackId=>klangHinweise().jeSpur.find(e=>e.trackId===trackId)?.hinweise??[],
      pegel:spurpegel, neueSpur, vorlage:vorlageHierher,
    });
    rasterAnsichten.push(renderer); return renderer;
  }
  /**
   * Die Beatgeräte des gezeigten Sequenzers für das Rack: aus der Sicht des Schreibwegs, damit ein eben
   * eingesetztes Gerät mit seiner Quittung erscheint. Geräte gibt es nur global.
   */
  function geraeteFuerRack() {
    if (!geraeteRack || ort!=='global') return null;
    const name=client.standInfo()?.name;
    return {liste:geraeteListe(schreibweg.projekt()),katalog:geraeteRack.katalog?.()??null,tonart:tonartVon(schreibweg.projekt()),
      istZu:g=>geraeteRack.istZu(name,g),umschalten:g=>geraeteRack.umschalten(name,g),
      fenster:(g,knopf)=>geraeteRack.fenster(g,knopf),menue:(g,knopf)=>geraeteRack.menue(g,knopf),
      spurMenue:(spur,knopf)=>geraeteRack.spurMenue?.(spur,knopf)};
  }
  // Pegel, Stumm und Solo im Zeilenkopf: derselbe Mix, den der Mixer zeigt.
  spurpegel=erstelleSpurpegel({schreibweg,adresse:()=>ort,sende:befehl=>senden(befehl),melde:text=>zeigeStand(text,'warnung'),messung:pegelmessung()});
  rasterBauen(ruesteSeqNotenraster,host);
  const rack=schrittrasterHost ? rasterBauen(ruesteSeqSchrittraster,schrittrasterHost) : null;
  /** Wo man steht: im Lauf der Kopf, sonst die erste Spalte der Rackseite. Gerätefenster lesen denselben Ort. */
  const ortStand=erstelleOrt();
  // Die Abschnitte lesen nur (`seq-abschnitte-modell.js` kopiert, was es an den Noteneditor gibt).
  fahrtQuelleMelden(fahrtQuelle);
  if (abschnittHost) abschnitte=ruesteSeqAbschnitte(abschnittHost,{
    stand:()=>bereit?client.roh():null,platz:()=>platz,
    bedienbar:()=>bedienbar&&!beschaeftigt&&bereit&&ort===zielAdresse()&&!fremd
      &&!wiederverbinden&&!client.standInfo()?.nachladenNoetig&&!aufnahme.zustand().offen,
    bearbeiten:wunsch=>arbeit(async()=>{
      // Ein Abschnittsgriff ist genau ein PUT. Offene Klangregler werden
      // zuvor ausdrücklich gesichert und gehören nicht zu dieser Strukturtat.
      if(klangVersion!==klangGesichert||tempo!==null)throw Error('Klangänderung zuerst sichern lassen.');
      await sichern(()=>client.bearbeite(wunsch));
    },{ausRaster:abschnitte}),
    verlauf:tat=>arbeit(()=>projektVerlauf(tat),{ausRaster:abschnitte}),
  });
  async function listeHolen() {
    const anfrage=++listenAnfrage;
    const r=await fetch(`/projekte?token=${encodeURIComponent(token())}`);
    if (!r.ok) throw Error('Projektliste nicht erreichbar.');
    const daten=await r.json();
    if (anfrage!==listenAnfrage) return;
    const vorher=liste.value || client.standInfo()?.name;
    liste.replaceChildren();
    for (const p of daten.projekte??[]) {
      const o=el('option','',seqProjektAnzeige(p.name)); o.value=p.name; liste.append(o);
    }
    if (vorher && [...liste.options].some(o=>o.value===vorher)) liste.value=vorher;
    projektwahl.setze(daten.projekte??[]);
  }
  async function stoppen(seq=ort) {
    // Erst die Zeitlinienquittung beendet die Laufanzeige. Der Rasterstatus beschreibt
    // den kanonischen Plan nicht.
    const deck=seq==='global'?null:seq;
    await befehlWarten({...seqStop(neueId()),seqDeck:deck},'ok');
    await befehlWarten(seqZeitlinieStopp(neueId(),deck));
    await laufEndeImStatus(seq);
  }
  /**
   * Die zwei Quittungen sagen „angenommen“, nicht „angehalten“: Der Klangstatus meldet `laeuft` weiter, bis der
   * Audiothread den Stopp ausgeführt hat — bei spielender Zeitlinie zählt dort auch ihre Position (`server/state.rs`,
   * `SequenzerStatus.laeuft`). Meldet sie nach der Frist noch einen Lauf, hat jemand anderes gestartet — dann gilt
   * wieder der Hinweis. Keine Zeit als Ersatz für den Beleg: Die Frist begrenzt nur das Warten.
   */
  function laufEndeImStatus(seq,fristMs=2000) {
    if (seq!==zielAdresse() || !rasterLaeuft) return Promise.resolve(true);
    return new Promise(resolve=>{
      const w={ende:ok=>{if(!laufEndeWarter.delete(w))return;clearTimeout(w.timer);resolve(ok);}};
      w.timer=setTimeout(()=>w.ende(false),fristMs);
      laufEndeWarter.add(w);
    });
  }
  /** Der Laufzustand der Auftragslogik für die offene Adresse, aus der letzten Meldung der Engine. */
  function laufUebernehmen(seq) {
    const e=laufMeldungen.get(seq)??null;
    spielend=!!e?.spielend; liveProjekt=e?.aktiv?e.projekt??null:null;
    // Ob die Engine nach jedem Schreiben selbst neu plant, sagt jede Meldung der Zeitlinie, nicht nur die eigene Quittung.
    folgt=!!e?.aktiv && e.folgen===true;
    laufBindung=laufBindungAusMeldung(e);
    stilleMerken(e);
    if (!spielend) laufAnker=null;
  }
  function uebernommen() {
    const s=client.roh(), o=seqBesitzer(s.projekt,s.adresse);
    // Nach einem Wechsel gilt, was an der neuen Adresse läuft. An derselben bleibt der Stand: `laufBindung` kann dort schon
    // einer Klang-Tat gefolgt sein, die Meldung dazu ist noch unterwegs.
    const gewechselt=!bereit || ort!==s.adresse;
    ort=s.adresse; bereit=true; uebernahmeOffen=false;
    if (gewechselt) { laufUebernehmen(ort); laufAnker=null; }
    else stilleMerken(laufMeldungen.get(ort));
    platz=Math.max(0,o.muster.findIndex(m=>m.id===o.zustand.selectedPatternId));
    klangGesichert=klangVersion; tempo=null; fremd=null; statusFehler=null; klageSatz='';
    // Ein frisch gelesenes Dokument hat keinen ungesicherten Klang mehr; ein offenes Klangladen eines Geräts gilt
    // dem alten Dokument (das neue lädt seinen Klang selbst).
    klangFehler=null; klangLadenOffen=null; laufAufnehmen();
    merken(s.name,ort); liste.value=s.name; projektwahl.offen(s.name);
  }
  /**
   * Slices aus dem Schnitt, die noch in kein Projekt übernommen sind. Der Schnitt
   * merkt je Stimme, welchen Ausschnitt die Engine bestätigt hat (`seq-adresse.js`).
   * Übernommen wird nur, was die Engine an dieser Adresse jetzt noch trägt — nach
   * einem Neustart oder einem anderen Sample auf der Stimme gibt es nichts zu
   * übernehmen, und der Merker verfällt.
   */
  function sliceWunsch(seq,behalten=false) {
    const wunsch=sliceGemerkt(seq);
    if (!wunsch) return null;
    const engine=seq===zielAdresse() ? klangStatus?.clipAusschnitte : null;
    const noch=Array.isArray(engine) ? wunsch.filter(z=>engine[z.nr] && engine[z.nr].anfang===z.anfang
      && engine[z.nr].laenge===z.laenge && engine[z.nr].abtastrate===z.abtastrate) : [];
    if (!noch.length) { if (!behalten) sliceVergessen(seq); return null; }
    return noch.map(z=>z.nr);
  }
  const sliceSatz=n=>`${n===1?'1 Ausschnitt':`${n} Ausschnitte`} aus dem Schnitt übernommen`;
  async function slicesUebernehmen(seq,slices) {
    const anzahl=Math.max(Number(klangStatus?.stimmen)||1,Math.max(...slices)+1);
    if (Number.isInteger(klangStatus?.stimmen) && anzahl>klangStatus.stimmen) await befehlWarten({type:'seqVoices',id:neueId(),anzahl,
      seqDeck:seq==='global'?null:seq},'ok');
    await sichern(()=>client.klangUebernehmen(slices));
    sliceVergessen(seq);
  }
  /** Welches Projekt die Engine an dieser Adresse gebunden hat. Der Stand
   * kommt nach `hello` unaufgefordert (`seqZeitlinie`), also auch in eine
   * frisch geladene Seite, und für jede Adresse. */
  const liveVon=seq=>{ const e=laufMeldungen.get(seq); return e?.aktiv ? e.projekt??null : null; };
  /** Spielt sie dort gerade genau dieses? */
  const laeuftSchon=(name,seq)=>!!laufMeldungen.get(seq)?.spielend && liveVon(seq)===name;
  /** Das alte Raster spielt an dieser Adresse, die Zeitlinie nicht. */
  const rasterSpielt=seq=>rasterLaeuft && !laufMeldungen.get(seq)?.spielend && seq===zielAdresse();
  /** „Neu laden“ verwirft den Entwurf mit Absicht. */
  async function oeffnen(name,seq=ort,wahl={}) {
    nachtragWort='';
    await dokumentOeffnen(name,seq,wahl);
    if (wahl.neuLaden) return;
    try {
      const griffe=schreibweg.nachtragen(await tagebuch.nachlass(name),{tempoSetzen:eingabe=>{ tempo=eingabe; planKlangSichern(); tagebuchBald(); }});
      if (griffe) nachtragWort=`${griffe===1?'Ein Griff':`${griffe} Griffe`} vom letzten Mal nachgetragen · `;
    } catch(e) { globalThis.console?.warn?.(`Studio: Nachtrag gescheitert: ${e?.message??e}`); }
  }
  async function dokumentOeffnen(name,seq,{neuLaden=false,vonSelbst=false}) {
    zeigeStand('Projekt wird geladen …');
    if (!neuLaden) await klangSichern();
    // Spielt die Engine genau dieses Projekt schon, wird nur das Dokument gelesen und angebunden. Auch „Neu laden“
    // hält nicht an.
    const laeuft=laeuftSchon(name,seq);
    // Dasselbe gilt für einen Beat des Rasters. Das bloße Sichtbarwerden liest nur;
    // die Engine bleibt, wie sie ist.
    const raster=vonSelbst && !laeuft && rasterSpielt(seq);
    if (!laeuft && !raster) await stoppen(seq);
    await client.oeffnen(name,seq); uebernommen();
    // Slices aus dem Schnitt gehen ins Projekt, bevor dessen Klang geladen wird.
    const slices=sliceWunsch(seq);
    if (slices) await slicesUebernehmen(seq,slices);
    const sliceStand=ok=>{
      if (slices && ok) zeigeStand(`${client.standInfo().name} · ${sliceSatz(slices.length)} · gesichert`,null);
    };
    // Den laufenden Raster-Beat nennt das Meldeband; der Stand sagt nur, was geöffnet ist.
    if (raster) { uebernahmeOffen=true; zeigeStand(`${name} · geöffnet`,null); return; }
    if (laeuft) {
      const s=client.standInfo();
      // Diese Fassung spielt schon: Ein früherer Aktivierungsfehler ist damit erledigt.
      if (spielend && laufBindung?.revision===s.revision) { aktivFehler=null; zeigeStand(`${s.name} · gesichert`,null); return; }
      // Die Datei ist jünger als der laufende Plan: Nachfolger an der
      // laufenden Stelle einsetzen, nicht anhalten.
      sliceStand(await liveAktivieren(false,spielend)); return;
    }
    zeigeStand('Noten sind geladen · Engine wird verbunden …');
    sliceStand(await liveAktivieren(true,false));
  }
  /** `stand`: ein früherer Stand des Projekts, `{dokument, name}`. */
  async function neuAnlegen(seq=zielAdresse(),{vonSelbst=false,kopieren=false,nurKlang=false,mitKickBass=false,stand=null}={}) {
    zeigeStand('Neues Projekt wird vorbereitet …');
    await klangSichern();
    // Eine Absage kommt, bevor etwas anhält.
    if (nurKlang && seqEingefroren(client.roh().projekt)) throw Error('Dieses Stück hat eingefrorene Spuren: zuerst auftauen, dann neu beginnen.');
    // Der Name aus dem Feld „Neues Stück“ gilt für alle vier Wege; ist er vergeben, bekommt er die nächste Zahl.
    const eigen=stand||vonSelbst?'':projektName(neuName.value).trim();
    if (nurKlang || kopieren || eigen) await listeHolen();
    // „Kick und Bass“ kommt fertig an, bevor hier etwas anhält. Gelingt es nicht, beginnt das Stück leer, und der letzte
    // Satz sagt, was fehlt.
    let anfang=null, fehlt='';
    if (mitKickBass) {
      try { anfang=await kickUndBass({holen:(pfad,o)=>fetch(`${pfad}${pfad.includes('?')?'&':'?'}token=${encodeURIComponent(token())}`,o)}); }
      catch(e) { fehlt=String(e?.message||e); }
    }
    const raster=vonSelbst && rasterSpielt(seq);
    if (!raster) await stoppen(seq);
    // Nur die automatische Erstübernahme liest den Live-Stand samt Slices.
    // „Leer neu“ benutzt feste Vorgaben, „Kopie“ das bestätigte Dokument.
    const slices=vonSelbst?sliceWunsch(seq):null;
    // „Neu mit Klang“ liest den Stand nur, die Kopie davon macht `seqStueckOhneNoten`. Ein Beat, der nur nach seiner
    // Uhrzeit heißt, bekommt eine neue Uhrzeit statt des Zusatzes „neu“.
    const original=stand?.dokument??anfang??(nurKlang?client.roh().projekt:kopieren?client.stand().projekt:null), alt=client.standInfo()?.name??'';
    const belegt=[...liste.options].map(o=>o.value);
    const name=stand?.name??(eigen?freierProjektName(eigen,belegt):nurKlang && seqProjektAnzeige(alt)===alt?seqNeuerName(alt,belegt)
      :kopieren?kopieName(alt,belegt):nameFuer());
    // Mit einer eigenen Form ist es ein neues Stück, keine Variante des offenen.
    await sichern(()=>client.neu(name,seq,original,stand||anfang?'stand':vonSelbst?'snapshot':'leer',nurKlang?seqStueckOhneNoten:anfang?structuredClone:null)); uebernommen();
    if (eigen) neuName.value='';
    if (anfang) { const o=seqBesitzer(client.roh().projekt,seq),noten=o.muster[0]?.notes??[]; spurZiel=o.spuren.findLastIndex(t=>noten.some(n=>n.trackId===t.id)); }
    if (slices || !vonSelbst) { sliceVergessen(seq); sliceOffen=false; }
    if (raster) { uebernahmeOffen=true; zeigeStand(`${client.standInfo().name} · gesichert`,null); }
    else {
      zeigeStand('Noten sind geladen · Engine wird verbunden …');
      // „Kick und Bass“ spielt, sobald es steht. Jeder andere Weg zu einem Stück bleibt still.
      if (await liveAktivieren(true,!!anfang) && slices) zeigeStand(`${client.standInfo().name} · ${sliceSatz(slices.length)} · gesichert`,null);
    }
    try { await listeHolen(); } catch(e) { zeigeStand(`${client.standInfo().name} · Projektliste nicht geladen: ${e.message}`,'error','neuLaden'); }
    if (fehlt) zeigeStand(`${client.standInfo().name} · leer angelegt, Kick und Bass fehlen: ${fehlt}`,'warnung');
    return !!anfang;
  }
  /** Ein früherer Stand als eigenes Projekt. Das offene bleibt, wie es ist. */
  async function standOeffnen(quelle,zeit) {
    zeigeStand('Projekt wird geladen …');
    const dokument=await staende.dokument(quelle,zeit);
    await listeHolen();
    await neuAnlegen(zielAdresse(),{stand:{dokument,name:standName(quelle,zeit,new Set([...liste.options].map(o=>o.value)))}});
  }
  /** Noch kein einziges Projekt auf der Platte: Wer hier neu ist, sieht die Startprojekte, ohne den Projektnamen als Taste zu erraten. */
  let ersterStart=false;
  /** Das jüngste eigene Sequenzerprojekt auf der Platte. Die Namen tragen
   * ihr Datum vorn, die Buchstabenfolge ist also die Zeitfolge. */
  async function juengstesProjekt() {
    try {
      const r=await fetch(`/projekte?token=${encodeURIComponent(token())}`);
      if (!r.ok) return null;
      const alle=((await r.json()).projekte??[]).map(p=>p.name);
      ersterStart=!alle.length;
      return alle.filter(n=>/^Sequenzer \d{4}-\d{2}-\d{2} /.test(n)).sort().at(-1)??null;
    } catch { return null; }
  }
  async function adresseOeffnen(seq,{neuLaden=false}={}) {
    // Reihenfolge: was die Engine hier gerade spielt, dann was dieser Browser sich
    // gemerkt hat, dann das jüngste Sequenzerprojekt der Platte.
    const live=neuLaden ? null : liveVon(seq);
    const merk=gemerkt(seq);
    const name=live ?? merk ?? (seq==='global' ? await juengstesProjekt() : null);
    // Ohne „Neu laden“ kommt dieser Aufruf vom bloßen Sichtbarwerden.
    const vonSelbst=!neuLaden;
    if (!name) {
      await neuAnlegen(seq,{vonSelbst});
      if (ersterStart && await startstuecke) projektband.dispatchEvent(new CustomEvent('seqstartzeigen',{bubbles:true}));
      ersterStart=false; return;
    }
    try { await oeffnen(name,seq,{neuLaden,vonSelbst}); }
    catch(e) {
      // Netzwerk- und Validierungsfehler legen keine neuen Kopien an.
      if (e.status!==404 && (name===merk || name===live)) throw e;
      await neuAnlegen(seq,{vonSelbst});
    }
    try { await listeHolen(); } catch(e) { zeigeStand(`${client.standInfo().name} · Projektliste nicht geladen: ${e.message}`,'error','neuLaden'); }
  }
  /**
   * Klingt an dieser Adresse gerade die Kette dieses Projekts? Dann ist ein Musterknopf nur noch eine
   * Ansicht: `selectedPatternId` geht nicht in die gespielte Folge ein (`folge_von` in
   * `engine/src/projekt/planung/compiler.rs`: die Kette, sonst `playingPatternId`).
   */
  const ketteKlingt=(name,owner)=>spielend && liveProjekt===name
    && !!owner.zustand.chainEnabled && (owner.zustand.chain?.length??0)>0;
  // ── Musterwahl ohne Warten
  // Der Klick zeigt das Muster im nächsten Bild, der Befehl geht sofort hinaus, und die Datei folgt, sobald die Hand
  // ruht.
  let wahlOffen=false, wahlLaeuft=false, wahlTimer=null;
  /** `takte`: so viele wartet der Wechsel auf seine Grenze, 0 heißt jetzt gleich. Was mit dem Drop einschlägt, nimmt immer die nächste
   * Eins, auch wenn es schon auf eine spätere wartet. */
  async function wahlSpielen(takte) {
    // Wer ein Muster wählt, hört wieder die Datei, auch wenn die Engine den ersten Befehl ablehnt.
    if (ort==='global') probehoeren.loslassen();
    wahlOffen=true; wahlTakte=zumDrop!==null ? 1 : takte;
    if (wahlLaeuft) return;
    wahlLaeuft=true;
    let ok=true;
    try {
      // Kommt unterwegs eine weitere Wahl, geht danach nur noch die letzte hinaus.
      while (wahlOffen) {
        wahlOffen=false;
        // Ein eben gedrehtes Tempo steht im Plan selbst: Es muss vor ihm in der Datei stehen.
        if (tempo!==null) await starte(klangSichern);
        ok=await liveAktivieren(false,null,null,true,{takte:spielend ? wahlTakte : 0});
      }
    } finally { wahlLaeuft=false; }
    wahlSichern(ok);
  }
  /** Wie lange eine Wahl wartet: wie im Studio eingestellt. Am Deck nie kürzer als bis zur nächsten Eins, denn daneben läuft ein Titel. */
  const bisWechsel=amDeck=>Math.max(amDeck ? 1 : 0,wechselTakte());
  function wahlSichern(gespielt=true) {
    clearTimeout(wahlTimer);
    wahlTimer=setTimeout(async()=>{
      wahlTimer=null;
      if (wahlLaeuft) return;
      const name=client.standInfo()?.name;
      try { await client.musterWahlSichern({beiNeuemStand:r=>{laufBindung=laufBindungNachKlangTat(laufBindung,r);}}); }
      catch(e) { zeigeStand(`${name??''} · Musterwahl nicht gesichert — ${klartext(e.message)}`); return; }
      // Nahm die Engine den Befehl nicht an, holt sie die Wahl jetzt aus der Datei.
      if (!gespielt && client.standInfo()?.name===name) await liveAktivieren();
    },WAHL_SICHERN_MS);
  }
  /** Minus und Plus an der Musterlänge im Rack: ein Rückgängig-Schritt, sofort in der Sicht, Noten bleiben, wo sie sind. Eine Absage kommt
   * vor der Schlange: Darin nähme sie bis zur Quittung jedem Bild die Sicht. */
  function musterTakte(takte) {
    if (!musterBedienbar()) { versuch(); return; }
    const seq=ort,nr=platz,laenger=p=>seqMitMusterLaenge(p,seq,nr,seqLaengeAusTakten(takte,p.ppq));
    try { laenger(schreibweg.projekt()); schreibweg.dokument(laenger).catch(e=>zeigeStand(klartext(e.message),'error')); }
    catch(e) { zeigeStand(klartext(e.message),'error'); }
  }
  /**
   * Ein Klick auf einen leeren Platz: Dort entsteht ein leeres Muster, so lang wie das gezeigte, und geht auf. Ein
   * Rückgängig-Schritt in der Schlange des Schreibwegs, nichts wird gesperrt.
   */
  let angelegt=null,nurGezeigt=null,legtAn=false;
  const kamVon=new Map();
  /** Im Lauf angelegt und noch nie gespielt: Nach dem Halt gilt, was zu sehen ist, auch nach F5 und beim Ausgeben. */
  function gezeigtesGilt() {
    const id=nurGezeigt; nurGezeigt=null;
    if (id!==null && bereit && id===rasterBindung?.muster) { client.musterWahl({gewaehlt:id,spielt:id,kette:false}); wahlSichern(); }
  }
  async function musterAnlegen(nr) {
    // Ein Doppelklick ist eine Tat: Der zweite kommt, bevor die Engine den ersten bestätigt hat.
    if (legtAn) return;
    const seq=ort,hier=platz,name=client.standInfo()?.name;
    legtAn=true;
    try { await schreibweg.dokument(p=>seqMusterAnlegen(p,seq,nr,hier)); }
    catch(e) { zeigeStand(`Muster ${nr+1} ist nicht angelegt: ${klartext(e.message)}`,'error'); return; }
    finally { legtAn=false; }
    if (!bereit || ort!==seq || client.standInfo()?.name!==name || platz!==hier) return;
    const neu=seqBesitzer(client.roh().projekt,ort).muster[nr]; if (!neu) return;
    const alt=platz; angelegt=neu.id; kamVon.set(neu.id,seqBesitzer(client.roh().projekt,ort).muster[alt].id);
    await waehlePlatz(nr);
    if (nurGezeigt===neu.id) zeigeStand(`Muster ${alt+1} spielt · noch ein Klick wechselt`);
  }
  /**
   * `inKette`: ein Block der eingeschalteten Kette — nur ansehen, auch im Stillstand. `amDeck`: Auf dem Pult gibt es nichts anzusehen.
   * Dort heißt der Druck „spiel das“, auch wenn gerade der Ablauf läuft.
   */
  async function waehlePlatz(nr,inKette=false,amDeck=false) {
    const sperre=musterSperre();
    if (sperre) {
      // Läuft nur ein Auftrag (meist die Klangsicherung ab 0,5 s nach einem Reglerzug), geht die letzte Wahl danach
      // hinaus.
      wahlWunsch=sperre.code==='auftrag' && wartbar() ? {nr,inKette,amDeck,ort,name:client.standInfo()?.name} : null;
      versuch(); return;
    }
    wahlWunsch=null;
    const s=client.roh(),owner=seqBesitzer(s.projekt,ort),ziel=Number.isInteger(nr)?owner.muster[nr]:null, ablauf=ketteKlingt(s.name,owner);
    if (nr===platz && !(amDeck && ablauf)) {
      // Noch einmal auf die Kachel, die auf ihren Takt wartet: jetzt gleich, am Deck auf der nächsten Eins. Wartet sie dort schon darauf,
      // bleibt es dabei.
      if (wartendesMuster!==null && wartendesMuster===rasterBindung?.muster) { if (!amDeck || wahlTakte>1) await wahlSpielen(amDeck ? 1 : 0); }
      else if (ziel && ziel.id===nurGezeigt) { nurGezeigt=null; client.musterWahl({gewaehlt:ziel.id,spielt:ziel.id,kette:false}); binden(); zeichneSteuerung(); await wahlSpielen(bisWechsel(amDeck)); }
      return;
    }
    if (!ziel) { await musterAnlegen(nr); return; }
    const klangSpuren=m=>{ try { return seqKlangSpuren(s.projekt,ort,m); } catch { return null; } };
    const index=Math.max(0,klangSpuren(owner.muster[platz])?.findIndex(t=>t.id===owner.spuren[stimme()]?.id)??0);
    // Bei laufender Kette wechselt der Klick nur die Ansicht. Im Stillstand oder ohne Kette spielt das gewählte
    // Muster, im Lauf `nahtlos` an derselben Stelle.
    const neuImLauf=spielend && liveProjekt===s.name && ziel.id===angelegt; angelegt=null;
    const nurAnsicht=inKette || (ablauf && !amDeck) || neuImLauf;
    nurGezeigt=neuImLauf && !ablauf ? ziel.id : null;
    client.musterWahl(nurAnsicht?{gewaehlt:ziel.id}:{gewaehlt:ziel.id,spielt:ziel.id,kette:false});
    if (owner.muster[platz]?.notes.length) zuletztVoll=owner.muster[platz].id;
    platz=nr;
    const tracks=klangSpuren(ziel), spur=tracks?.length ? owner.spuren.findIndex(t=>t.id===tracks[Math.min(index,tracks.length-1)].id) : -1;
    // Die Spur geht voran, sie zeichnet hier nichts: Ein offenes Tempo sichert `wahlSpielen` im selben Zug, und solange ein Auftrag
    // läuft, wechselt niemand die Spur. Dann der Befehl, dann das Bild.
    if (spur>=0 && spur!==stimme()) waehleStimme(spur,{gleich:false});
    const zurueck=wartendesMuster!==null && ziel.id===klingendesMuster;
    const spielt=nurAnsicht ? null : wahlSpielen(zurueck ? 0 : bisWechsel(amDeck));
    dockSpaeter(); binden();
    if (nurAnsicht) wahlSichern(); else await spielt;
  }
  /**
   * Solange der Drop hält, wird ein Muster nur vorgemerkt: Beim Loslassen ist es auf die nächste Eins bestellt, und dort schlagen
   * beide ein. Noch einmal gewählt, ist es wieder vergessen.
   */
  let zumDrop=null;
  /** Ein Deck des Pults führt das Stück. */
  let deckWill=false;
  const stueckLaeuft=()=>liveAnzeige.spielt('global',jetzt());
  const zumDropZeigen=()=>{ for (const k of platzknoepfe()) { const hier=String(zumDrop!==null && Number(k.dataset.platz)===zumDrop); if ((k.dataset.zumDrop??'false')!==hier) k.dataset.zumDrop=hier; } };
  function musterGreifen(nr,amDeck=false) {
    const owner=client.roh()?.projekt && drop?.haelt() && spielend && ort==='global' ? seqBesitzer(client.roh().projekt,ort) : null;
    if (!owner || (!amDeck && ketteKlingt(client.roh().name,owner))) { void waehlePlatz(nr,false,amDeck).catch(()=>{}); return; }
    const ziel=owner.muster[nr];
    if (!ziel) return;
    zumDrop=nr===zumDrop || ziel.id===klingendesMuster ? null : nr;
    drop.merkeMuster(zumDrop===null ? null : {name:String(nr+1),spiele:async()=>{ wechselAntwort=null; await waehlePlatz(nr,false,amDeck); return wechselAntwort; }});
    zumDropZeigen();
  }
  drop?.beiStand(s=>{ if (s.lage==='ruht' && zumDrop!==null) { zumDrop=null; zumDropZeigen(); } });
  musterleiste.addEventListener('click',e=>{
    const k=e.target.closest('[data-platz]'); if (!k) return;
    e.preventDefault(); e.stopImmediatePropagation();
    // Strg + Klick hängt das Muster an die Kette; das bearbeitete bleibt dabei stehen.
    if (e.ctrlKey && kettenleiste && k.dataset.fehlt!=='true') { kettenleiste.anhaengen(Number(k.dataset.platz)); return; }
    musterGreifen(Number(k.dataset.platz));
  },true);
  const klangMenue=globalThis.document?.body ? erstelleMusterKlangMenue({wirt:document.body,
    projekt:()=>schreibweg.projekt?.() ?? client.roh?.()?.projekt ?? null,
    tat:rumpf=>{
      if (!bereit || ort!=='global') return Promise.reject(Error('Klang je Muster gibt es nur im globalen Sequenzer.'));
      return schreibweg.tat(rumpf);
    },
    adresse:()=>ort, tempo:async(id,an)=>{
      if (tempo!==null) await starte(klangSichern);
      const wechsle=p=>mitEigenemTempo(p,ort,id,an);
      // Eine Absage kommt, bevor etwas in der Schlange steht.
      wechsle(schreibweg.projekt());
      await schreibweg.dokument(wechsle);
    },
    beiFehler:satz=>zeigeStand(`${client.standInfo()?.name??''} · ${satz}`,'error')}) : null;
  const klangMenueOeffnen=(k,lage={})=>{
    if (!klangMenue || musterSperre()) { versuch(); return; }
    const p=schreibweg.projekt?.() ?? client.roh?.()?.projekt ?? null;
    let id=null;
    try { id=p ? seqBesitzer(p,ort).muster[Number(k.dataset.platz)]?.id ?? null : null; } catch { id=null; }
    if (id) klangMenue.oeffne(k,id,lage);
  };
  musterleiste.addEventListener('contextmenu',e=>{
    const k=e.target.closest('[data-platz]'); if (!k) return;
    e.preventDefault();
    klangMenueOeffnen(k,{x:e.clientX,y:e.clientY});
  });
  musterleiste.addEventListener('keydown',e=>{
    const k=e.target.closest?.('[data-platz]'); if (!k) return;
    if (e.key==='ContextMenu' || (e.key==='F10' && e.shiftKey)) { e.preventDefault(); klangMenueOeffnen(k); }
  });
  /**
   * Schritte zurück und vor im Projektverlauf: Strg+Z/Strg+Y und das Paar der Werkleiste. Kein Druck geht verloren: Was
   * kommt, solange ein Schritt oder ein anderer Auftrag läuft, wird gezählt und im selben Zug abgearbeitet; Vor hebt ein
   * wartendes Zurück auf.
   */
  let verlaufOffen=0, verlaufUnterwegs=0, verlaufAuftrag=null, verlaufGesichert=false;
  /** Vor dem ersten Schritt gefragt, der jüngste zuerst: Was nur in der Hand der Oberfläche lebt (die freie Fahrtschleife, „Breite“
   * im Mixer, solange es aufgeht), endet zuerst. */
  const vorZurueck=[];
  function verlaufZaehlen(schritt) {
    // Höchstens so weit, wie es Schritte gibt: Wer zehnmal zu oft zurück drückt, kommt mit einem Vor wieder einen vor.
    // Solange der Klang noch nicht gesichert ist, kommt vielleicht gerade einer dazu; der zählt mit.
    const v=client.roh()?.verlauf??{};
    const zurueck=(v.rueckgaengig??0)+schreibweg.ausstehend()+(verlaufGesichert?0:1)-verlaufUnterwegs, vor=(v.wiederholen??0)+verlaufUnterwegs;
    verlaufOffen=Math.max(-Math.max(0,vor),Math.min(Math.max(0,zurueck),verlaufOffen+schritt));
  }
  function verlaufFahren(tat) {
    const schritt=tat==='rueckgaengig'?1:-1;
    if (verlaufAuftrag) { verlaufZaehlen(schritt); return verlaufAuftrag; }
    let frei=null;
    if (schritt>0) for (const w of vorZurueck) if ((frei=w.tat()??null)!==null) break;
    if (frei===true) return Promise.resolve();
    if (!musterBedienbar() && !verlaufWartbar()) { versuch(); return Promise.resolve(); }
    const seq=ort,name=client.standInfo()?.name,derselbe=()=>ort===seq && client.standInfo()?.name===name;
    verlaufOffen=schritt; verlaufGesichert=false;
    verlaufAuftrag=(async()=>{
      // Wird die Schleife gerade gesichert, steht sie danach im Projekt, und der Schritt nimmt sie zurück.
      if (frei) await frei;
      while (!musterBedienbar()) {
        versuch();
        if (!verlaufWartbar()) return;
        await wennFrei(); if (!derselbe()) return;
      }
      await starte(async()=>{
        await klangSichern();
        await schreibweg.fertig();
        verlaufGesichert=true;
        while (verlaufOffen && derselbe()) {
          const vorher=client.roh()?.projekt; let basis=null, gefahren=0;
          // Alle wartenden Schritte nacheinander; der Klang der Engine zieht einmal am Ende nach.
          while (verlaufOffen && derselbe()) {
            const richtung=Math.sign(verlaufOffen),welche=richtung>0?'rueckgaengig':'wiederholen';
            if (!(client.roh()?.verlauf?.[welche]>0)) { verlaufOffen=0; break; }
            verlaufOffen-=richtung; verlaufUnterwegs=richtung;
            // Gerätefenster und Inspektor lesen danach neu: `projektVerlauf` selbst meldet `gelesen`.
            try { await projektVerlauf(welche); } finally { verlaufUnterwegs=0; }
            if (!gefahren++) basis=verlaufBasis;
          }
          if (!gefahren) return;
          verlaufBasis=basis;
          await nachVerlaufLive(vorher);
        }
      });
    })().finally(()=>{ verlaufAuftrag=null; verlaufOffen=0; });
    return verlaufAuftrag;
  }
  /** Steht nur ein Auftrag im Weg, wartet der Schritt auf ihn; jede andere Sperre nennt ihren Grund. */
  const verlaufWartbar=()=>musterSperre()?.code==='auftrag' && !!wartbar();
  // Wem eine Taste gehört, entscheidet `tastenrecht.js`: Wer tippt, behält alles.
  const recht=erstelleTastenrecht(karte);
  // Strg+Rad stellt im Studio Regler und zoomt Zeitflächen; daneben vergrößerte es sonst die ganze Seite.
  ohneSeitenzoom(karte);
  let rackZuletzt=false;
  karte.addEventListener('pointerdown',e=>{
    if (host.contains?.(e.target)) rackZuletzt=false; else if (schrittrasterHost?.contains?.(e.target)) rackZuletzt=true;
  },true);
  karte.addEventListener('keydown',e=>{
    if (e.target.closest('dialog')) return;
    const schritt=recht.verlauf(e);
    if (schritt) {
      // Der ganze Arbeitsplatz besitzt seinen Projektverlauf. Capture verhindert auch
      // einen zweiten Auftrag der beiden Raster.
      e.stopImmediatePropagation();
      if (e.altKey) return;
      e.preventDefault();
      if (e.repeat) return;
      verlaufFahren(schritt);
      return;
    }
    if (String(e.key).toLowerCase()==='s' && (e.ctrlKey||e.metaKey) && !e.altKey && !e.shiftKey) {
      recht.nimm(e);
      if (e.repeat) return;
      // Eine halb getippte Zahl gilt wie nach Eingabe.
      if (e.target.tagName==='INPUT' && e.target.type==='number') e.target.blur?.();
      void jetztSichern(); return;
    }
    if (!bereit) return;
    // Mit Umschalt spielt die Leertaste im Kreis: die gewählten Takte, sonst die letzten; noch einmal, und das Stück geht weiter.
    if (e.key===' ' && e.shiftKey && recht.leertaste(e)) { recht.nimm(e); if (!e.repeat) kreis.umschalten(); return; }
    if (transport && recht.leertaste(e)) {
      recht.nimm(e);
      if (e.repeat) return;
      // Ein gesperrter Start nennt seinen Grund auch der Leertaste.
      if (transport.disabled) { if (musterSperre()) versuch(); return; }
      transport.click(); return;
    }
    const ziffer=recht.ziffer(e);
    if (ziffer) { recht.nimm(e); musterGreifen(ziffer-1); return; }
    // M und S schalten die gewählte Spur, während die Maus am Regler bleibt; K sucht einen Klang.
    const k=recht.buchstabe(e);
    if (k==='m' || k==='s') {
      recht.nimm(e);
      if (!e.repeat) rasterAnsichten.some(r=>r.schalteGewaehlte?.(k==='s' ? 'solo' : 'stumm'));
      return;
    }
    if (k==='k') { recht.nimm(e); if (!e.repeat) klangSuchen(); return; }
    // Nach einem Mausgriff am Drehknopf geht vor, was im Studio gerade etwas bedeutet: Entf nimmt die gewählten Noten, Pos1 den
    // gesetzten Startpunkt. Sonst sprängen beide den Wert weg, den die Hand eben gefunden hat.
    if (recht.knopfNachMaus(e) && (e.key==='Delete' || e.key==='Backspace'
      ? (rackZuletzt?[...rasterAnsichten].reverse():rasterAnsichten).some(r=>r.auswahlEntfernen?.())
      : e.key==='Home' && (startpunkt()!==null || weiterAnders()))) {
      recht.nimm(e);
      if (e.key==='Home') startpunktSetzen(null);
    }
  },true);
  // Strg + C, X, V und D der gewählten Takte gelten im ganzen Studio: Nach dem Musterwechsel liegt der Fokus auf der Kachel,
  // nicht im Raster. In der Rolle gehören alle vier ihr, auch Strg + X, das sie nicht kennt: Es träfe sonst die Takte aller
  // Spuren statt der gewählten Noten.
  const strg=(e,...k)=>(e.ctrlKey||e.metaKey) && !e.altKey && k.includes(String(e.key).toLowerCase());
  karte.addEventListener('keydown',e=>{
    if (!strg(e,'c') || recht.tippt(e) || !host.contains?.(e.target) || !rasterAnsichten.some(r=>r.auswahl?.().length)) return;
    for (const r of rasterAnsichten) r.takteAblageVergessen?.();
  },true);
  karte.addEventListener('keydown',e=>{
    if (e.defaultPrevented || !strg(e,'c','x','v','d') || recht.tippt(e) || e.target.closest('dialog,select') || host.contains?.(e.target)) return;
    if (rasterAnsichten.some(r=>r.takteTaste?.(e))) recht.nimm(e);
  });
  // Strg + A wählt die Töne der Spur, von überall im Studio. Erst beim Aufsteigen: In der Rolle hat sie ihre Taste da schon
  // selbst genommen.
  karte.addEventListener('keydown',e=>{
    if (e.defaultPrevented || !strg(e,'a') || e.shiftKey || recht.tippt(e) || e.target.closest('dialog')) return;
    recht.nimm(e);
    if (!e.repeat) rasterAnsichten.some(r=>r.allesWaehlen?.());
  });
  // Texteingaben erhalten zuerst ihre eigenen Hörer und die native
  // Undo-Aktion. Nur die Weitergabe an den fremden Panelverlauf endet hier.
  karte.addEventListener('keydown',e=>{
    if (recht.tippt(e) && (e.ctrlKey||e.metaKey) && ['z','y'].includes(e.key.toLowerCase())) e.stopPropagation();
  });
  // Stopp zuerst und außerhalb jeder Reihe.
  transport?.addEventListener('click',e=>{
    e.preventDefault();e.stopImmediatePropagation();
    if (seqTransportWahl({spielend:zeitlinieLaeuft()})==='stopp') { void stoppSofort(); return; }
    losgehen();
  },true);
  vonVorn.addEventListener('click',()=>{ if (!zeitlinieLaeuft()) losgehen(true); });
  /** Was „Start“ statt der Datei spielt, solange es zu sehen ist: ein gebauter Vorschlag. */
  const vorStart=[];
  /** `kreisen`: Takte aus dem Raster sollen kreisen; das meint immer das Muster dort. */
  function losgehen(gewohnt=false,kreisen=false) {
    // „Von vorn“ meint das Stück, nicht den Kreis.
    if (gewohnt) kreis.aus();
    const statt=kreisen ? null : vorStart.find(w=>w.da());
    if (statt) { statt.tat(); return; }
    starte(async()=>{
      const r=await seqTransportGriff({wahl:'start',klangSichern:klangSichernStreng,
        starten:async({klangLaden,fehler})=>{
          // Eine echte CAS-Absage ist ein fremder Stand, kein Klangfehler: Sie hält den Start auf.
          if (fehler?.konflikt) throw fehler;
          const ok=await startAmStartpunkt(klangLaden,gewohnt);
          // Mit dem Klang der Datei gestartet.
          if (klangLaden && ok) { klangGesichert=klangVersion; klangFehler=null; }
          return ok;
        }});
      if (r.klangFehler && klangVersion!==klangGesichert) klangFehlerSetzen(r.klangFehler);
      else if (r.klangFehler) zeigeStand(`${client.standInfo()?.name??'Projekt'} · gestartet mit dem Klang der Datei · Klang nicht gesichert: ${r.klangFehler.message}`);
    });
  }
  // Pos1: der Startpunkt zurück an den Anfang. In der Blasenphase, damit Reiter, Anschlagbalken, Schieber und
  // Auswahllisten ihre eigene Pos1 behalten; ohne gesetzten Startpunkt bleibt die Taste unberührt.
  karte.addEventListener('keydown',e=>{
    if (e.key!=='Home' || e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
    if (e.target.closest('input,select,textarea,[contenteditable],[role="slider"],[role="tab"],[role="listbox"],[role="menu"],dialog')) return;
    if (startpunkt()===null && !weiterAnders()) return;
    e.preventDefault(); startpunktSetzen(null);
  });
  rasterStopp.addEventListener('click',()=>{
    if (!rasterLaeuft || spielend) return;
    // Nur das alte Raster hält an. War die Übernahme offen, bekommt die Engine
    // danach von selbst Klang und Plan des Projekts, angehalten (`zeichne`).
    starte(async()=>{
      const seq=ort??zielAdresse();
      await befehlWarten({...seqStop(neueId()),seqDeck:seq==='global'?null:seq},'ok');
      zeigeStand(`${client.standInfo()?.name??'Projekt'} · Raster-Beat angehalten`,null);
    });
  });
  laenge.addEventListener('change',()=>{
    const takte=laenge.valueAsNumber, musterplatz=platz;
    // Höchstens 4096 Takte wie die Schnittfläche. Die Absage nennt die Grenze und
    // stellt das Feld auf die Länge des Musters zurück.
    const hoechstens=Number(laenge.max)||Infinity;
    if (!Number.isSafeInteger(takte) || takte<1 || takte>hoechstens) {
      laenge.value=laengeGebunden;
      zeigeStand(`Ein Muster hat 1 bis ${hoechstens} ganze Takte – so viele wie die Schnittfläche. Länge unverändert.`);
      return;
    }
    starte(async()=>{
      await klangSichern();
      await sichern(()=>client.aendere(p=>seqMusterLaenge(p,ort,musterplatz,seqLaengeAusTakten(takte,p.ppq))));
      await liveAktivieren();
    });
  });
  sichtTakt.addEventListener('change',()=>{
    const s=client.roh(),takt=sichtTakt.valueAsNumber;
    if (!s || !darfWechseln() || !Number.isSafeInteger(takt) || takt<1 || takt>Number(sichtTakt.max)) return;
    const m=seqBesitzer(s.projekt,s.adresse).muster[platz];
    const start=(takt-1)*s.projekt.ppq*4, end=Math.min(m.length.tick,start+8*s.projekt.ppq*4);
    rolleOeffnen(stimme());
    for(const r of rasterAnsichten)r.bereichZeigen?.({start:{tick:start,subTick:0},end:{tick:end,subTick:0}});
  });
  laden.addEventListener('click',()=>{const name=liste.value,seq=zielAdresse();if(name)starte(()=>oeffnen(name,seq),{entwurfVerwerfen:true,dokumentWechsel:true});});
  neu.addEventListener('click',()=>starte(()=>neuAnlegen(),{entwurfVerwerfen:true,dokumentWechsel:true}));
  projektkopie.addEventListener('click',()=>starte(()=>neuAnlegen(zielAdresse(),{kopieren:true}),{dokumentWechsel:true}));
  neuKlang.addEventListener('click',()=>starte(()=>neuAnlegen(zielAdresse(),{nurKlang:true}),{dokumentWechsel:true}));
  // Danach ist der Bass gewählt, und unten liegt seine Front.
  kickBass.addEventListener('click',()=>starte(()=>neuAnlegen('global',{mitKickBass:true}),{dokumentWechsel:true}).then(da=>{ if (da) geraetZeigen(); }));
  erneut.addEventListener('click',()=>{
    if (quellziel && !bereit) {quelleVersucht=false;return;}
    const seq=zielAdresse(),s=client.standInfo(),name=seq===s?.adresse?s.name:gemerkt(seq);
    const a=aufnahme.zustand();
    starte(()=>name?oeffnen(name,seq,{neuLaden:true}):adresseOeffnen(seq,{neuLaden:true}),
      {entwurfVerwerfen:true,dokumentWechsel:true,ausAufnahme:a.offen&&!a.an&&!a.pending&&!!fremd});
  });
  // Der Name erscheint beim Tippen so, wie das Stück heißen wird; Enter legt es leer an.
  neuName.addEventListener('input',()=>{
    const roh=neuName.value,sauber=projektName(roh);
    if (sauber===roh) return;
    const ab=projektName(roh.slice(0,neuName.selectionStart??roh.length)).length;
    neuName.value=sauber; neuName.setSelectionRange?.(ab,ab);
  });
  neuName.addEventListener('keydown',e=>{if(e.key==='Enter'){e.preventDefault();neu.click();}});
  versionSichern.addEventListener('click',()=>starte(async()=>{
    const version=await client.versionSichern(`Version ${nameFuer().slice('Sequenzer '.length)}`);
    await listeHolen();zeigeStand(`„${seqProjektAnzeige(version.name)}“ vollständig gesichert · Live-Wiedergabe läuft unverändert weiter.`,null);
  }));
  // Ein gehaltener Regler sendet seinen eigenen Befehl je Bewegung (das ist sein Klang, kein Plan); gesichert und — wo
  // es der Plan braucht — getauscht wird erst nach dem Loslassen. Gemeint sind die Pegel der Stimmen, Sends und die
  // Klangregler.
  karte.addEventListener('pointerdown',e=>{
    if (e.target.closest?.('select')) return;
    if (e.button===0 || e.target.closest?.('input[type="range"]')) reglerGriff=true;
  },true);
  const griffEnde=()=>{ if (!reglerGriff) return; reglerGriff=false; planKlangSichern(); };
  for (const art of ['pointerup','pointercancel']) globalThis.addEventListener?.(art,griffEnde,true);
  // `blur` nicht in der Fangphase: Dort käme jedes blur des Dokuments an — auch das
  // des Feldes, das beim Griff zum Regler den Fokus abgibt, und der Griff gälte
  // sofort als beendet. So meldet sich nur das Fenster selbst (Fensterwechsel mitten
  // im Zug).
  globalThis.addEventListener?.('blur',griffEnde);
  function klangAenderung(e) {
    if (!bereit || ort!==zielAdresse() || !e.target.closest('.seq-klangseite,.seq-spurkarte,.seq-werkleiste,.seq-stimmenzahl,.seq-fx-tafel,.seq-rampe-zeile,.seq-sendpult')) return;
    // Hörpegel und Ausgang gehören nicht zum Stück: Wer leiser dreht, ändert und sichert nichts.
    if (e.target.closest('#seq-editor-deck,#seq-start,#seq-tempo-direkt,#seq-gain,#seq-ziel,.seq-angleich,.seq-projektband,.seq-musterleiste,.seq-kettenleiste,.seq-export-platz')) return;
    if (e.target.id==='seq-bpm') {
      const bpm=Number(e.target.value)/10;
      if (tempoGilt(bpm)) {
        tempo={bpm,muster:tempoZiel(client.roh()?.projekt,gezeigtesMuster())}; tagebuchBald();
        if (ort==='global' && tempo.muster===null) for (const b of fundamentBefehle(client.roh()?.projekt,bpm)) senden(b);
      }
    } else klangVersion++;
    // Änderungen während HTTP erhalten eine eigene Generation.
    planKlangSichern();
  }
  karte.addEventListener('change',klangAenderung);
  karte.addEventListener('input',klangAenderung);
  function verbindungReset() {
    verbindungsFolge++;
    client.verbindungReset?.();
    wiederverbinden ||= bereit;kontextPrueft=false;
    kontextLetzter='';kontextZeit=-Infinity;
    clearTimeout(timer);timer=null;
    aufnahme.unterbrechen('Verbindung unterbrochen · bestätigte Aufnahme als Entwurf erhalten.');aufnahmePunkt=null;
    rasterAufnahmeAn=false;
    laufRevisionen.clear(); laufMeldungen.clear(); laufUebernehmen(ort); folgenUnbekannt=false;
    // Die letzte Lage bleibt stehen und rollt weiter, bis die Engine nach `hello` sagt, was gilt.
    liveAnzeige.neuVerbunden(jetzt()); kreis.vergissLeitung();
    for (const w of [...laufEndeWarter]) w.ende(false);
    if (!bereit) autoZiel=null;
    for (const q of quittungen.values()) {
      clearTimeout(q.timeout); q.reject(Error('Die Engineverbindung wurde neu aufgebaut.'));
    }
    quittungen.clear();
  }
  /** Der Ladezustand des Sequenzerprojekts als Kennwort für die Agentensicht. */
  function ladezustand(info) {
    if (dokumentWechselt) return 'laedt';
    if (!info) return 'ohneProjekt';
    if (info.nachladenNoetig) return 'nachladen';
    if (!bereit) return 'laedt';
    return beschaeftigt ? 'arbeitet' : 'bereit';
  }
  function kontextMelden() {
    // Auch ohne Audio melden: Gerade dann soll der Agent den Sperrgrund lesen können. Getrennt
    // meldet ohnehin niemand — die Engine kennt die Sitzung dann nicht.
    if(!sitzung()||kontextUnterwegs||engineGrund==='getrennt')return;
    if(jetzt()-kontextZeit<500)return;
    const info=client.standInfo(),draft=rasterStand(),wahl=rasterBindung?rack?.takteWahl?.():null;
    const tick=schritt=>Math.round(schritt*rasterBindung.ppq/4);
    const sicht={sitzung:sitzung(),adresse:zielAdresse(),sichtbar:!!istOffen(),projekt:info?.name??null,
      revision:info?.revision??null,muster:rasterBindung?.muster??null,spur:sichtSpur,
      entwurf:!!(draft.entwurf||draft.pending||draft.geste||schreibweg.ausstehend()>0||aufnahme.zustand().offen||klangVersion!==klangGesichert||tempo!==null),
      sperrgrund:musterSperre()?.code??engineGrund??null,
      arbeitsbereich:globalThis.document?.body?.dataset?.arbeitsbereich||null,
      ladezustand:ladezustand(info),
      // Was er im Raster markiert hat, ist gemeint, wenn er zum Agenten „hier“ sagt.
      ...(wahl?{takte:{vonTick:tick(wahl.von),bisTick:tick(wahl.bis)}}:{})};
    const text=JSON.stringify(sicht);
    // Unverändert nur als Lebenszeichen: Die Engine nennt eine Sicht bis 10 s nach ihrer Meldung „frisch“
    // (`server/seq_kontext.rs`).
    if(text===kontextLetzter&&jetzt()-kontextZeit<8000)return;
    kontextUnterwegs=true;kontextZeit=jetzt();
    void fetch(`/seq-kontext?token=${encodeURIComponent(token())}`,{method:'PUT',headers:{'Content-Type':'application/json'},
      body:JSON.stringify({...sicht,folge:++kontextFolge})}).then(r=>{if(r.ok)kontextLetzter=text;}).catch(()=>{}).finally(()=>{kontextUnterwegs=false;});
  }
  return {
    /** Wo weitere Musterwerkzeuge hingehören. */
    werkzeugHost:werkzeugflaeche,
    /** Die eine Schreibschlange für Gerätefenster und Inspektor. */
    schreibweg,
    /** Pegel, Stumm und Solo der Spuren: derselbe Weg für Raster und Besetzung. */
    spurpegel,
    /** Eine gesungene Zeile liegt neu auf der Spur: Die Rolle zeigt sie ganz, und `satz` steht an ihr. */
    zeileZeigen:(satz,warnt)=>{for(const r of rasterAnsichten)r.zeileZeigen?.(satz,warnt);},
    /** Ein Satz, der etwas Misslungenes nennt, im Meldeband. */
    klage(satz) { klageSatz=klartext(satz); klageZeit=jetzt(); insProtokoll(satz,klageSatz); zeichneKlangzustand(); },
    /** Wo man steht: `aktuell()`, `abonniere(fn)`. */
    ort:{aktuell:()=>ortStand.aktuell(),abonniere:fn=>ortStand.abonniere(fn)},
    /** Zurück und Vor der Werkleiste: wie viele Schritte und ihre Namen; `null`, solange nichts gebunden ist. */
    verlaufStand() {
      const s=client.roh(); if (!s || !bereit) return null;
      const v=s.verlauf??{},frei=vorZurueck.find(w=>w.da?.());
      // `offen`: wie viele Schritte noch kommen, zurück positiv, vor negativ. Gesperrt ist das Paar nur, wenn ein Druck
      // nichts bewirken könnte: Läuft bloß ein Auftrag, wird der Druck gezählt.
      return {rueckgaengig:(v.rueckgaengig??0)+schreibweg.ausstehend()+(frei?1:0),wiederholen:v.wiederholen??0,
        marke:frei?frei.marke??'Fahrtschleife':v.marke?klartext(v.marke):null,markeVor:v.markeVor?klartext(v.markeVor):null,offen:verlaufOffen,
        bedienbar:!!verlaufAuftrag||musterBedienbar()||verlaufWartbar()};
    },
    verlaufFahren,
    /** `wunsch` ist `{nummer, vorMs?, werte?, muster?, kette?}`. */
    standHolen(wunsch) {
      return arbeitWennFrei(async()=>{
        if (!bereit || ort!=='global') throw Error('Das Projekt ist gerade nicht bereit.');
        await klangSichern(); await schreibweg.fertig();
        // Das Zurück danach führt zu dem Muster, das jetzt klingt: Dafür muss es in der Datei stehen.
        await client.musterWahlSichern({beiNeuemStand:r=>{laufBindung=laufBindungNachKlangTat(laufBindung,r);}});
        const vorher=client.roh()?.projekt;
        await projektVerlauf({...wunsch,tat:'standHolen'}); await nachVerlaufLive(vorher);
        return client.roh()?.verlauf?.schritt??null;
      });
    },
    /** `{marke?, da(), tat()}`: Was vor dem ersten Schritt zurück endet. `tat()` sagt `true` (erledigt), `null` (nichts da) oder
     * gibt ein Versprechen, auf das der Schritt wartet. Zurück kommt das Abmelden. */
    vorZurueck(weg) { vorZurueck.unshift(weg); return ()=>{ const i=vorZurueck.indexOf(weg); if (i>=0) vorZurueck.splice(i,1); }; },
    /** Wie viele Schritte zurück es gibt, samt dem, was noch unterwegs ist. */
    schrittZahl:()=>(client.roh()?.verlauf?.rueckgaengig??0)+schreibweg.ausstehend()+(klangVersion!==klangGesichert||tempo!==null ? 1 : 0),
    /** `{da(), tat()}`: Solange `da()` gilt, spielen „Start“, Leertaste und „Von vorn“ `tat()` statt der Datei. Zurück kommt das Abmelden. */
    vorStart(weg) { vorStart.unshift(weg); return ()=>{ const i=vorStart.indexOf(weg); if (i>=0) vorStart.splice(i,1); }; },
    /** Eine Gerätetat über den Schreibweg; der Fuß sagt „sichert …“, „gesichert“ oder den Satz der Absage. */
    geraetTat(rumpf) {
      if (!bereit || ort!=='global') return Promise.reject(Error('Beatgeräte gibt es nur im globalen Sequenzer'));
      const davor=schreibweg.projekt(), auftrag=schreibweg.tat(rumpf), folge=spurFolge, nr=stimme();
      // Mit einer Spur oder einem Gerät rücken alle dahinter auf: Gewählt bleibt die Spur, nicht ihre Nummer. Sonst drehte der
      // nächste Regler an einer fremden Spur.
      if (['geraetEntfernen','seqSpurEntfernen'].includes(rumpf?.tat)) auftrag.then(()=>{
        const zurSpur=spurNummer(folge,seqBesitzer(client.roh().projekt,ort).spuren);
        if (zurSpur>=0 && zurSpur!==nr && stimme()===nr && darfWechseln({still:true})) waehleStimme(zurSpur);
      },()=>{});
      // Neue oder entfernte Gerätespuren brauchen ihren Klang in der Engine: Erst damit hat der globale Sequenzer
      // so viele Stimmen wie das Projekt Spuren, und Rack und Rolle können sie wählen. Werte, Presets und Namen
      // wendet der Folger der Engine an; ein Klangladen dafür ersetzte im Lauf den Plan und ließ Stimmen abreißen.
      const brauchtKlang=['geraetAnlegen','geraetEntfernen','seqSpurEntfernen'].includes(rumpf?.tat);
      auftrag.then(()=>{ if (brauchtKlang) klangHolen(davor); },
        e=>zeigeStand(`${client.standInfo()?.name??''} · ${e.message}`,'error'));
      return auftrag;
    },
    /** Neue Spuren samt ihren Noten als eine Änderung am ganzen Dokument, ein Rückgängig-Schritt. */
    spurenEinsetzen(lokal) {
      if (!bereit || ort!=='global') return Promise.reject(Error('Neue Spuren mit Noten gibt es nur im globalen Sequenzer'));
      // Verglichen wird mit dem Stand, auf dem die Änderung gerechnet ist: Davor kann noch ein Klangsichern hinausgegangen sein.
      let davor=null;
      const auftrag=schreibweg.dokument(p=>{ davor=p; return lokal(p); });
      auftrag.then(()=>klangHolen(davor),
        e=>zeigeStand(`${client.standInfo()?.name??''} · ${e.message}`,'error'));
      return auftrag;
    },
    /** Den laufenden Plan mit einem Schwung hören, der noch nicht gesichert ist. */
    schwungHoeren(schwung) {
      const s=client.standInfo(); if (!bereit || !s || !spielend) return Promise.resolve(false);
      return aktivierung(s.name,mitLaufstelle({seqDeck:s.adresse==='global'?null:s.adresse,klangLaden:false,spielen:true,schwung}));
    },
    // Der Ablauf: Kette schreiben, ein Muster daraus nur zeigen, ab einem Takt spielen, sehen, wo man ist.
    /** `ganz`: Die Vorwegnahme ändert mehr als die Kette und geht als ganzes Dokument hinaus, in einem Schritt. */
    ketteTat(rumpf,lokal,ganz=false) {
      if ('kette' in client.musterWahlOffen(client.standInfo()?.name)) client.musterWahl({kette:rumpf.an});
      return (ganz?schreibweg.dokument(lokal):schreibweg.tat(rumpf,lokal)).catch(e=>{ zeigeStand(`${client.standInfo()?.name??''} · ${e.message}`,'error'); throw e; });
    },
    /** Ein gebautes Stück übernehmen: Kopien, Kette und Vermerk als eine Änderung am ganzen Dokument, ein Schritt zurück. */
    stueckSchreiben(lokal) {
      if ('kette' in client.musterWahlOffen(client.standInfo()?.name)) client.musterWahl({kette:true});
      probehoeren.loslassen();
      return schreibweg.dokument(lokal).catch(e=>{ zeigeStand(`${client.standInfo()?.name??''} · ${e.message}`,'error'); throw e; });
    },
    /** Dasselbe erst hören: `hoere(von, projekt, takt)`, `hoert()`, `ende()`. */
    stueckHoeren:probehoeren,
    zeigeMuster:nr=>waehleInKette(nr),
    /** Wo es nichts anzusehen gibt, heißt ein Druck „spiel das“: ab der nächsten Eins, auch aus dem Ablauf heraus. */
    spieleMuster:nr=>musterGreifen(nr,true),
    /** Je Spur, ob sie klingt (Stumm, Solo und was gerade nur unter dem Finger gilt); `null`, solange nichts gebunden ist. */
    tore:()=>bereit?spurpegel?.tore()??null:null,
    /** Was dort kreiste, endet; ein Sprung im Stück lässt den Kreis, in den er trifft. */
    async stueckAb(takt,beginnt=false) { if (!bereit) return false; if (beginnt) kreis.aus(); else kreis.springt(takt); await schreibweg.fertig(); return liveAktivieren(false,true,takt,true,{sprung:true}); },
    kettenLage:()=>ketteJetzt,
    /** Spielt die Engine schon, was in der Datei steht? Nach einem Schreiben im Lauf erst, wenn sie neu geplant hat. */
    spieltFassung:()=>laufBindung?.revision===client.standInfo()?.revision,
    /** Name des offenen Projekts (für den Lagespeicher der Gerätefenster). */
    projektName:()=>bereit ? client.standInfo()?.name ?? null : null,
    /** Gehört die Spur `nr` des gezeigten Sequenzers zu einem Gerät? `{ geraet, rolle }` oder null. */
    geraetVonSpur(nr) {
      const s=client.roh(); if (!s || !bereit || ort!=='global') return null;
      const spur=seqBesitzer(schreibweg.projekt(),ort).spuren[nr]; if (!spur) return null;
      for (const g of geraeteListe(schreibweg.projekt())) {
        const r=(g.rollen??[]).find(x=>x.spur===spur.id); if (r) return {geraet:g,rolle:r.rolle,spur};
      }
      return null;
    },
    /**
     * Eine Notenquelle aus einem Schnittfenster zur Laufzeit: derselbe Weg wie
     * `?seqQuelle=` beim Laden, ohne neues Fenster. Gilt die Quelle, öffnet das
     * nächste Bild genau diese Revision.
     */
    quelleSetzen(ziel) {
      if (!darfWechseln()) throw Error('Im Studio liegt ein ungesicherter Notenentwurf – zuerst sichern oder verwerfen.');
      quellziel=ziel; quellfehler=null; quelleVersucht=false; quelleLaufzeit=true;
      quellstand.hidden=false; quellstand.textContent=`Notenquelle aus dem Schnitt: ${ziel.projekt} · wird geprüft …`;
    },
    /** Das Dock steht noch auf dem vorigen Muster und folgt im nächsten Bild. */
    dockWartet:()=>dockWartet,
    /** Wählt eine Spur wie ein Klick auf ihre Zeile: Die Zeile steht sofort, der Rest folgt im nächsten Bild. */
    spurWaehlen:spurImRaster,
    /** Die Kennungen der in der Piano Roll gewählten Noten. */
    notenAuswahl:()=>rasterAnsichten.flatMap(r=>r.auswahl?.()??[]),
    /** Rollt das Raster zur gewählten Spur. */
    spurZeigen:()=>{for (const r of rasterAnsichten) r.zeigeGewaehlte?.();},
    /** Schreibt Angaben eines Werkzeugs in `extensions` des Projekts (Tonart, Akkordspeicher), ohne die Wiedergabe anzufassen. */
    erweiterungSetzen(paket) {
      if (!bereit) return Promise.reject(Error('Es ist kein Projekt offen'));
      return arbeit(()=>metadatenSichern(p=>{p.extensions={...p.extensions,...paket};}));
    },
    noteGesendet:b=>{aufnahme.gesendet(b,jetzt());},
    /**
     * Das Tempofeld im Kopf, sobald ein Muster dieses Sequenzers ein eigenes Tempo trägt: die Zahl des gezeigten Musters auf eine
     * Stelle und seine Nummer, wenn es sein eigenes ist. Sonst `null`: Dann zeigt das Feld, was die Engine meldet.
     */
    tempoGezeigt() {
      const p=client.roh()?.projekt;
      if (!bereit || ort!==zielAdresse() || !traegtTempi(p,ort)) return null;
      const id=gezeigtesMuster();
      return {bpm:Math.round(tempoVon(id)*10)/10,nr:tempoZiel(p,id)===null ? null : platz+1};
    },
    /** Eine Eingabe, die nicht dem gilt, was gerade klingt: Sie geht ins Stück, die Musik behält ihr Tempo. Eine, mit der die
     * eingeschaltete Kette in zwei Tempi stünde, ist eine Absage mit Satz. `false`: Sie gilt dem, was klingt, und geht wie immer
     * zuerst an die Engine. */
    tempoMerken(bpm) {
      if (!bereit || !tempoGilt(bpm)) return false;
      const p=client.roh()?.projekt, muster=tempoZiel(p,gezeigtesMuster()), satz=eingabeSatz(p,ort,{bpm,muster});
      if (satz) { zeigeStand(satz,'error'); return true; }
      if (!spielend || liveProjekt!==client.standInfo()?.name || klingendesMuster===null || muster===tempoZiel(p,klingendesMuster)) return false;
      tempo={bpm,muster}; tagebuchBald(); planKlangSichern();
      return true;
    },
    /**
     * Das Stück auf einem Deck des Pults: was dort zu zeigen ist und die Griffe daran. Gemeint ist immer das Stück. Bearbeitet das Studio
     * gerade den Sequenzer eines Decks (`woanders`), ist es nicht gebunden: Anhalten geht trotzdem, alles andere erst, wenn das Studio zu
     * ihm zurückgekommen ist.
     */
    amDeck:{
      hole() { if (!deckWill) { deckWill=true; neuesBild(); } },
      spielt:stueckLaeuft,
      /** Das Kürzel des Decks, dessen Sequenzer das Studio gerade bearbeitet, sonst `null`. */
      woanders:()=>{ const z=zielAdresse(); return z==='global' ? null : z; },
      /** Wie das Stück heißt, das die Engine trägt. `null`: Sie kennt noch keines, und ihr Tempo ist die Vorgabe. */
      name:()=>laufMeldungen.get('global')?.projekt??null,
      /** Zehnmal je Sekunde gefragt, darum ohne Kopie. `null`, solange kein Stück gebunden ist. */
      stand() {
        const s=client.roh(),info=client.standInfo(); if (!s || !info || !bereit || ort!=='global') return null;
        const o=seqBesitzer(s.projekt,ort),lage=liveAnzeige.lage({adresse:ort,offen:info.name},jetzt());
        // Verborgen zeichnet das Studio nicht; was klingt und was wartet, muss die Musterwahl trotzdem wissen.
        if (!istOffen()) { klingendesMuster=lage.klingt; wartenZeigen(lage.wartet); }
        return {name:info.name,projekt:s.projekt,muster:o.muster,spuren:o.spuren,bpm:tempoVon(lage.klingt),gewaehlt:o.muster[platz]?.id??null,zumDrop,frei:!musterSperre(),
          spielt:lage.spielt,klingt:lage.klingt,tick:lage.klingtTick,wartet:lage.wartet,ablauf:o.zustand.chain?.length?ketteKlingt(info.name,o):null};
      },
      waehle(nr) { if (ort==='global') musterGreifen(nr,true); },
      /** Zurück in den Ablauf, auf der nächsten Eins und von vorn. */
      ablauf() {
        const s=client.roh(),o=s && bereit && ort==='global' ? seqBesitzer(s.projekt,ort) : null;
        if (!o?.zustand.chain?.length || ketteKlingt(s.name,o)) return;
        if (musterSperre()) { versuch(); return; }
        const satz=kettenTempoSatz(s.projekt,ort,o.zustand.chain);
        if (satz) { zeigeStand(satz,'error'); return; }
        client.musterWahl({kette:true}); void wahlSpielen(bisWechsel(true)).catch(()=>{});
      },
      spiele() { if (stueckLaeuft()) return true; if (!bereit || ort!=='global' || musterSperre()) { versuch(); return false; } losgehen(); return true; },
      halte:()=>stoppSofort('global'),
      zumAnfang() { if (bereit && ort==='global') startpunktSetzen(null); },
    },
    effektProjektStand() { const s=client.standInfo(); return {name:s?.name,revision:s?.revision,nr:0}; },
    async effektStand(nr) {
      return arbeitWennFrei(async()=>{
        await klangSichern();
        const s=client.roh(),info=client.standInfo();
        if(!bereit||ort!==zielAdresse()||!s||s.nachladenNoetig) throw Error('Sequenzerprojekt ist nicht bereit.');
        const owner=seqBesitzer(s.projekt,s.adresse),track=owner.spuren[nr];
        if(!track) throw Error('Diese Stimme gehört nicht zum Projekt.');
        return {name:info.name,revision:info.revision,nr:0,spurId:track.id,
          dokument:structuredClone(s.projekt),verlauf:structuredClone(s.verlauf),
          weg:'Spur: EQ und Filter → diese Reihe → Fader → Send. Gesichert im Projekt.'};
      });
    },
    /**
     * Der leichte Befehl eines Wertreglers: ein Wert in die gebaute Folge dieser Stimme. Auf einem Kanal, der die
     * Sendkopplung noch nicht getrennt hat, rechnet die Engine Echo- und Hallmix mal Send; der Wert geht darum so
     * hinaus, wie sie ihn hält. Nur an der eigenen Adresse und mit geladenem Projekt.
     */
    effektLiveBefehl(nr,effektId,param,wert) {
      const s=client.roh(); // je Zug am Regler: nie kopieren
      if(!bereit||ort!==zielAdresse()||!s||!Number.isInteger(nr)||!effektId||!Number.isFinite(wert)) return null;
      const kanal=seqBesitzer(s.projekt,s.adresse)?.spuren?.[nr]?.channel;
      const effekt=kanal?.effects?.find(e=>e.id===effektId);
      if(!effekt) return null;
      const getrennt=kanal.legacyParameters?.lv2SerialEffects===true;
      const send=Number.isFinite(kanal.effectSend)?kanal.effectSend:1;
      const wirk=param==='mix'&&!getrennt&&['echo','hall'].includes(effekt.kind)?wert*send:wert;
      return {type:'effektParam',ziel:{art:'stimme',seqDeck:ort==='global'?null:ort,stimme:nr},
        effekt:effektId,param,wert:wirk};
    },
    effektLiveSenden:(befehl)=>senden(befehl)!==false,
    /**
     * `option`: `wert` — eine Werttat aus einem Regler; `live`. Ändert sie nur Werte, liegen sie schon in der gebauten
     * Folge: dann kein Klangladen und keine Neuplanung, nur das Projekt sichert. Ohne `stand` (Effektkette im Dock)
     * gilt der Stand unter dem Schloss, und es wird nichts kopiert.
     */
    async effektTat(stand,inhalt,option={}) {
      // Läuft gerade die Klangsicherung, wartet die Tat auf sie; sie gilt danach nur demselben Projekt an derselben
      // Adresse. Eine eigene Klangsicherung überholt das offene Fenster nicht: Der Wert wird unten absolut auf den
      // geltenden Stand gesetzt.
      const vorOrt=ort,vorName=client.standInfo()?.name;
      return arbeitWennFrei(async()=>{
        await klangSichern();
        const info=client.standInfo();
        if(!bereit||ort!==zielAdresse()) throw Error('Das Projekt ist gerade nicht bereit.');
        if(ort!==vorOrt||info.name!==vorName||(stand&&(info.name!==stand.name||!klangNachfolger(stand.revision,info.revision))))
          throw Error('Projekt oder Klangrevision wurde inzwischen geändert. Effekte erneut öffnen.');
        let effektId=inhalt.effektId;
        if(['rueckgaengig','wiederholen'].includes(inhalt.tat)) {
          const vorher=client.roh()?.projekt;
          await projektVerlauf(inhalt.tat);await nachVerlaufLive(vorher);
          const roh=client.roh(),s=structuredClone({projekt:roh.projekt,verlauf:roh.verlauf}),neu=client.standInfo();
          return {...stand,name:neu.name,revision:neu.revision,dokument:s.projekt,verlauf:s.verlauf};
        }
        let nurWerte=false;
        await sichern(()=>client.aendere((p,o)=>{
          const track=o.spuren.find(t=>t.id===inhalt.spurId);
          if(!track) throw Error('Effektziel gehört nicht zu diesem Sequenzer.');
          const getrennt=track.channel?.legacyParameters?.lv2SerialEffects===true;
          track.channel=kanalMitSeriellenEffekten(track.channel);
          const vorher=track.channel.effects??[];
          const neu=effektTat(vorher,inhalt);
          nurWerte=getrennt&&option.wert===true&&nurWertAenderung(vorher,neu.effekte);
          track.channel.effects=neu.effekte; effektId=neu.effektId;
          // Loslassen hält den Handwert: Führt eine Fahrt des bearbeiteten Musters einen der bewegten Regler (`option.felder`, die Namen im Projekt),
          // geht sie im selben Schritt aus. Die Engine hält den Wert der Hand, bis der neue Plan die Fahrt freigibt.
          const musterId=ortStand.aktuell()?.musterId??null;
          const bahnen=option.wert===true
            ? (option.felder??[]).flatMap(feld=>bahnenImMuster(p,[track.id],fxKennung(inhalt.effektId,feld),musterId)) : [];
          for(const b of p.automation??[]) if(bahnen.includes(b.id)) {b.enabled=false;nurWerte=false;}
          const lebt=new Set(neu.effekte.map(e=>e.id)),raus=new Set((p.automation??[]).filter(b=>b.effectId&&b.targetId===track.id&&!lebt.has(b.effectId)).map(b=>b.id));
          if(raus.size) {
            p.automation=p.automation.filter(b=>!raus.has(b.id));
            for(const m of p.patterns) if(m.automationIds) m.automationIds=m.automationIds.filter(id=>!raus.has(id));
            for(const n of ['fahrtschleifen','fahrtVorher']) for(const id of raus) if(p.extensions?.[n]) delete p.extensions[n][id];
          }
        },{ohneNoten:true}));
        // Der normale Klangstapel lädt dieselbe Folge in den Callback. Fehler lassen die Datei gesichert.
        const nurLive=nurWerte&&option.live===true;
        if(!nurLive||option.fehler?.()) await liveAktivieren(true);
        else {
          const tatOrt=ort,tatName=info.name;
          option.nachFehler?.(()=>{
            if(ort!==tatOrt||client.standInfo()?.name!==tatName) return;
            klangLadenOffen=tatOrt; klangLadenNachholen();
          });
        }
        // Die Effektkette im Dock liest das Projekt selbst und braucht keine Kopie.
        if(!stand) return {effektId};
        const s=client.roh(),neu=client.standInfo();
        return {...stand,name:neu.name,revision:neu.revision,dokument:structuredClone(s.projekt),effektId,verlauf:structuredClone(s.verlauf)};
      });
    },
    verbindungReset,
    darfWechseln,
    vorschauStoppen:()=>befehlWarten({type:'dateivorschauStop',id:neueId()},'ok'),
    /**
     * Ein Objektknopf ohne Kontext (kein Projekt an dieser Adresse): Die Sperrzeile am
     * Muster nennt sofort den Grund samt Ausweg. Ohne Sperre steht der Satz in der
     * Projektzeile.
     */
    objektVersuch() {
      if (musterSperre()) { versuch(); return; }
      zeigeStand('Objektaktionen brauchen ein geöffnetes Sequenzerprojekt an dieser Adresse – oben „Öffnen“ oder „Neu laden“.');
    },
    /**
     * Derselbe Kontext nur zum Lesen, ohne Kopie: `stand` ist der bestätigte Stand des Clients, der nie verändert, nur
     * ersetzt wird. Für Anzeigen je Bild und je Statusbericht (Reiter „Ausgeben“); wer ändert, nimmt `objektKontext`.
     */
    objektKontextLesen() {
      const s=client.roh();
      if (!s || !bereit || ort!==zielAdresse()) return null;
      return {stand:s,platz,spielend};
    },
    /** Objektaktionen benutzen denselben Wächter, CAS und Verlauf wie die Raster. */
    objektKontext() {
      const s=client.stand();
      if (!s || !bereit || ort!==zielAdresse()) return null;
      const o=seqBesitzer(client.roh().projekt,ort);
      return {stand:s,platz,trackId:o.spuren[stimme()]?.id,
        noteIds:rasterAnsichten[0]?.auswahl?.()??[],
        gesperrt:!!musterSperre() || feedback()!=='idle',
        grund:musterSperre()?.grund??(feedback()!=='idle'?'Zuerst alle Projektgriffe sichern.':''),
        spielend};
    },
    objektAktion(objekt,tat,{geaendert=false,klangLaden=false}={}) {
      if (musterSperre() || feedback()!=='idle') return Promise.reject(Error('Zuerst alle Projektgriffe sichern oder die Projektsperre aufheben.'));
      const s=client.standInfo();
      if (objekt.quelle.projekt!==s?.name || objekt.quelle.revision!==s.revision || objekt.quelle.seqDeck!==ort) {
        return Promise.reject(Error('Die Objektquelle hat gewechselt. Den Auftrag erneut beginnen.'));
      }
      return arbeit(async()=>{
        const ergebnis=await tat({stand:client.stand(),
          neueId,
          aendern:mutator=>sichern(()=>client.aendere(mutator)),
          variante:(name)=>client.objektVarianteSichern(name,objekt),
          befehl:(command,typ,frist=120000)=>befehlWarten(command,typ,frist)});
        if (geaendert && !(await liveAktivieren(klangLaden))) throw Error('Projektgriff gesichert · Live-Aktivierung fehlgeschlagen. Projektstand und Wiedergabe prüfen.');
        return ergebnis;
      });
    },
    /**
     * Rechnet das gesicherte Projekt offline zu einer Datei: `seqRendern` mit dem
     * Projektnamen, Antwort `seqGerendert`. Gerechnet wird, was auf der Platte steht —
     * darum erst, wenn nichts mehr offen ist. Die Zahl sind Durchläufe der Folge und
     * geht als `durchlaeufe` hinaus; `takte` meint auch hier Takte.
     */
    stemSpuren() {
      if(!bereit || ort!==zielAdresse())return [];
      const info=client.standInfo(),key=`${ort}:${info?.name}:${info?.revision}`;
      if(key===stemQuellKey)return stemQuellSpuren;
      // Nur lesen: Der Schlüssel wechselt mit jeder Revision.
      const owner=seqBesitzer(client.roh().projekt,ort);
      const folge=owner.zustand.chainEnabled&&owner.zustand.chain?.length
        ? owner.zustand.chain.map(g=>owner.muster.find(m=>m.id===g.patternId))
        : [owner.muster.find(m=>m.id===owner.zustand.playingPatternId)];
      const ids=new Set(folge.flatMap(m=>(m?.notes??[]).map(n=>n.trackId)));
      // Derselbe Name wie im Rack.
      const namen=spurNamen(client.roh().projekt,ort);
      stemQuellKey=key;stemQuellSpuren=owner.spuren.filter(s=>ids.has(s.id)).map(s=>({...s,name:namen.get(s.id)??seqSchrittName(s)}));
      return stemQuellSpuren;
    },
    /**
     * Der Plan eines Renders, bevor er rechnet: Länge, beim Stemexport dazu Abgriffe und die
     * geschätzte Rechenzeit am langsamsten Zielrechner. Rechnet nichts.
     */
    planen(durchlaeufe,stems=null) {
      const info=client.standInfo();
      if (!bereit || !info?.name || ort!==zielAdresse()) return Promise.reject(Error('Kein Projekt geladen.'));
      return befehlWarten({type:'seqRenderPlanen',id:neueId(),projekt:info.name,durchlaeufe,
        ...(stems?{stems:{...stems,erwarteteRevision:info.editRevision}}:{}),
        ...(ort==='global'?{}:{seqDeck:ort})},'seqRenderPlan',5000,'Die Engine hat keinen Plan genannt.');
    },
    /**
     * Bricht einen Export ab; `false`, wenn der Wunsch nicht hinausging. Der wartende `rendern` endet über die Absage der
     * Engine, nicht hier.
     */
    renderAbbrechen(exportId) { return senden(exportAbbrechen(neueId(),exportId))!==false; },
    rendern(name,durchlaeufe,zielSpitzeDbfs=null,ueberschreiben=false,stems=null,familie=false,nahtlos=false) {
      const info=client.standInfo();
      if (!bereit || !info?.name || info.nachladenNoetig || ort!==zielAdresse()) return Promise.reject(Error('Kein Projekt geladen.'));
      const sperre=musterSperre();
      if (sperre) return Promise.reject(Error(seqSperrSatz(sperre,'Rechnen')));
      // Die Datei trägt nicht den Klang, den man hört: erst sichern oder den Klang der Datei laden.
      if (klangFehler) return Promise.reject(Error(`${klangFehler.satz} – zuerst „${ZUSTANDSTATEN[klangFehler.tat]}“ in der Zeile unter den Mustern.`));
      const status=feedback();
      if (status==='error') return Promise.reject(Error('Die Engine hat den letzten Notenplan abgelehnt – „Neu laden“ oder der nächste Griff versucht es erneut.'));
      if (status!=='idle') return Promise.reject(Error('Das Projekt wird noch gesichert – gleich noch einmal.'));
      if (rendert) return Promise.reject(Error('Ein Beat wird schon gerechnet – sein Ergebnis abwarten.'));
      const source=client.stand();
      // Kein `arbeit()`: Das Rechnen dauert bis zu 120 s, mit Stems bis 600 s, und
      // `beschaeftigt` sperrte so lange Rack, Piano Roll und jeden Mustergriff.
      // Gerechnet wird ohnehin die gesicherte Datei; wer währenddessen weiterarbeitet,
      // ändert nur, ob der Familienverweis danach noch eindeutig zu dieser Quelle gehört
      // — die Prüfung davor und danach bleibt.
      rendert=true; zeichneSteuerung();
      return (async()=>{
        try {
          if(!(await client.pruefeWiederverbindung()).gleich) throw Error('Exportquelle wurde inzwischen geändert. Vor dem Rendern neu laden.');
          const result=await befehlWarten({...seqRendern(neueId(),name,null,info.name,durchlaeufe),
          ...(stems?{stems:{...stems,erwarteteRevision:info.editRevision}}:{}),
          ...(familie===true?{familie:true}:{}),
          // Eine Datei, die in sich schließt; ein Stemsatz hat sein eigenes Ende.
          ...(nahtlos===true&&!stems?{nahtlos:true}:{}),
          ...(ort==='global'?{}:{seqDeck:ort}),
          ...(zielSpitzeDbfs===null?{}:{zielSpitzeDbfs}),
          ...(ueberschreiben?{ueberschreiben:true}:{})},'seqGerendert',stems?600000:120000,'Die Engine hat den Beat nicht gemeldet.',{amFortschritt:true});
          // Wer beim Rechnen weiterarbeitet, tut nichts Falsches: Die Datei trägt dann den Stand vom Start, und nur der Vermerk
          // im Stück entfällt, weil er zu keinem Stand mehr eindeutig gehört.
          const datei=result.name || 'Die Datei', inzwischen=()=>zeigeStand(`${datei} ist fertig, mit dem Stand vom Start des Rechnens.`,null);
          try {
            // Endet der Export während einer Klangsicherung, steht die Platte schon auf der neuen Revision und der Client
            // noch auf der alten: erst danach vergleichen. Die Klangsicherung selbst ändert die Herkunft nicht.
            await wennFrei();
            const jetzt=client.standInfo();
            // Erst dieselbe Datei am selben Ort, dann dieselbe Revision auf der Platte.
            if(jetzt?.name!==info.name||!klangNachfolger(info.revision,jetzt?.revision)||ort!==info.adresse
                ||!(await client.pruefeWiederverbindung()).gleich) inzwischen();
            else await arbeitWennFrei(()=>metadatenSichern(p=>seqExportMerken(p,source,result)));
          }
          // Die Datei ist geschrieben; es fehlt nur der Verweis. Das ist ein
          // Hinweis, kein Fehlerzustand — sonst sperrte er das nächste Rechnen
          // mit dem falschen Satz „Notenplan abgelehnt“.
          catch(e) { if (e.konflikt) inzwischen(); else zeigeStand(`${datei} ist fertig. Der Vermerk im Stück ließ sich nicht sichern.`,null); }
          return result;
        } finally { rendert=false; zeichneSteuerung(); }
      })();
    },
    /** Wie viele Stücke mitkamen (ein Versprechen), und die Gruppe aufgeklappt zeigen. */
    startprojekte:{anzahl:startstuecke,zeige:()=>startgruppe.zeige()},
    /** Für Griffe ohne `input`/`change` (Stimme dazu, Stimme weg): Der
     * Klangstand der Engine hat sich geändert und gehört ins Projekt. */
    klangGeaendert() {
      if (!bereit || ort!==zielAdresse()) return;
      klangVersion++; planKlangSichern();
    },
    /** Trägt die Engine einen Klanggriff, der noch nicht im Projekt steht? Der Mixer fragt danach. */
    klangOffen: () => klangVersion!==klangGesichert,
    /** Welche Spuren gerade einen Klang auf Probe tragen; leer, sobald er bleibt oder zurückgestellt ist. */
    klangAufProbe(nummern) { aufProbe=[...nummern]; },
    // Die Shell verdeckt ein ungebundenes Raster mit diesem Zustand. Ein
    // angelegtes Projekt allein genügt nicht: Erst binden() liefert beiden
    // Ansichten ihre tatsächlich bestätigte Notenquelle.
    zustand:()=>({
      bereit:bereit && gebunden!==null && ort===zielAdresse() && !dokumentWechselt,
      laedt:beschaeftigt && dokumentWechselt,
      meldung:meldung.textContent,
      status:feedback(),speichert:sichert,entwurf:rasterStand().entwurf,geste:rasterStand().geste,
      aufnahme:aufnahme.zustand(),
      // Eigene Zustände: Satz und Griff, solange der Fehler besteht, sonst null. Das Meldeband liest sie.
      klangFehler:klangFehler?{...klangFehler,wort:ZUSTANDSTATEN[klangFehler.tat]}:null,
      aktivFehler:aktivFehler?{...aktivFehler,wort:ZUSTANDSTATEN[aktivFehler.tat]}:null,
      // Je Spur, was das Klangladen korrigiert: `{jeSpur: [{nr, trackId, hinweise}], allgemein: [satz]}`.
      klangHinweise:klangHinweise(),
    }),
    kanalName(nr) {
      return bereit ? kanalNamen[nr]??null : null;
    },
    kanalTonhoehe:nr=>kanalTonhoehen[nr]??0,
    async tonhoeheSetzen(nr,halbtoene) {
      // Alle 64 Stimmen wie Engine und `SEQ_MAX_STIMMEN`.
      if (!Number.isInteger(nr) || nr<0 || nr>=SEQ_MAX_STIMMEN) throw Error(`Stimme ${Number.isInteger(nr)?nr+1:nr} gibt es nicht – der Sequenzer hat höchstens ${SEQ_MAX_STIMMEN} Stimmen.`);
      if (!Number.isFinite(halbtoene) || Math.abs(halbtoene)>24) throw Error('Eine Sampletonhöhe von −24 bis +24 Halbtönen wählen.');
      const sperre=musterSperre();
      if (sperre) throw Error(seqSperrSatz(sperre,'Sampletonhöhe'));
      await befehlWarten({type:'seqClipTonhoehe',id:neueId(),stimme:nr,halbtoene,
        seqDeck:ort==='global'?null:ort},'ok');
      kanalTonhoehen[nr]=halbtoene;
      klangVersion++; planKlangSichern();
    },
    /** `grund` sagt, warum `an` falsch ist (`getrennt`, `ohneAudio`,
     * `deckOhneSequenzer`); ohne ihn nennt die Sperrzeile die Audio-Engine. */
    zeichne(s,an,grund=null) {
      // Die Kontextprüfung nach einer Wiederverbindung sperrt zusätzlich, ist aber kein Engine-Grund: Die
      // Sperrzeile bekommt die Engine-Hälfte und nennt die Prüfung als Auftrag.
      engineBereit=an; bedienbar=an&&!wiederverbinden&&!kontextPrueft; engineGrund=an?null:grund;
      liveAnzeige.leitung(engineGrund!=='getrennt',jetzt());
      klangStatus=s??null;
      rasterLaeuft=!!s?.laeuft;
      if (!rasterLaeuft) for (const w of [...laufEndeWarter]) w.ende(true);
      // Die offene Übernahme endet von selbst.
      if (uebernahmeOffen && spielend) uebernahmeOffen=false;
      // Nur an der offenen Adresse: `rasterLaeuft` ist der Stand der gewählten.
      if (uebernahmeOffen && ort===zielAdresse() && !rasterLaeuft && an && bereit && !beschaeftigt && !rasterStand().geste && !rasterStand().pending) {
        starte(uebernehmen);
      }
      klangLadenNachholen();
      const ziel=zielAdresse();
      const quelleLesbar=an||grund==='deckOhneSequenzer'||grund==='ohneAudio';
      if(quellziel&&!quelleVersucht&&quelleLesbar&&ziel!==quellziel.adresse&&!document.body?.dataset?.samplerWunsch){
        const zielWort=quellziel.adresse==='global'?'zum globalen Sequenzer':`zu Deck ${quellziel.adresse.toUpperCase()}`;
        quellstand.textContent=`Die Notenquelle gehört ${zielWort}. Dieses Ziel ist noch nicht gewählt oder verfügbar. Oben das passende Ziel wählen.`;
      }
      if (quellziel && !quelleVersucht && quelleLesbar && istOffen() && !beschaeftigt && ziel===quellziel.adresse) {
        quelleVersucht=true;autoZiel=ziel;
        // Herkunft öffnet nur die bestätigte Notenquelle. Kein Stop, kein
        // Klangladen, kein Musterwechsel im Dokument und keine Sliceübernahme.
        void arbeit(async()=>{
          await client.oeffnen(quellziel.projekt,ziel,quellziel);
          const bereich=seqQuellbereichPruefen(client.roh(),quellziel);
          uebernommen();platz=bereich.platz;
          return bereich;
        },{dokumentWechsel:true}).then(bereich=>{
          waehleStimme(bereich.stimme);binden(true);
          for(const r of rasterAnsichten)r.bereichZeigen?.(bereich.bereich);
          sichtTakt.value=String(Math.floor(quellziel.start.tick/(quellziel.ppq*4))+1);
          quellstand.textContent=`Quelle: ${quellziel.projekt} · Revision ${quellziel.revision} · ${quellziel.muster} · Tick ${quellziel.start.tick}:${quellziel.start.subTick} bis ${quellziel.end.tick}:${quellziel.end.subTick}`;
          zeigeStand('Notenquelle geprüft · Ansicht geändert · Wiedergabe unverändert.',null);
        }).catch(e=>{quellstand.textContent=e.message;})
          // Eine Quelle aus dem Schnitt gilt einmal: Danach öffnet ein Adresswechsel wieder
          // das Projekt seiner Adresse wie gewohnt.
          .finally(()=>{ if (quelleLaufzeit) { quelleLaufzeit=false; quellziel=null; } });
      }
      if(wiederverbinden&&an&&!beschaeftigt&&!kontextPrueft) {
        kontextPrueft=true;
        const folge=verbindungsFolge;
        void client.pruefeWiederverbindung({klang:true}).then(r=>{
          if(folge!==verbindungsFolge)return;
          wiederverbinden=false;
          if(!r.gleich) {fremd=r.revision;zeigeStand('Wieder verbunden · Projekt extern geändert · eigener Entwurf und Auswahl erhalten. Neu laden zum Verwerfen.','conflict');}
          else if(r.klangFehlt) {
            // Die Engine ist neu und trägt noch keinen Klang.
            klangVerloren=klangVersion!==klangGesichert;klangGesichert=klangVersion;klangFehler=null;uebernahmeOffen=true;
            zeigeStand('Wieder verbunden · Projekt und Auswahl erhalten · der Klang wird neu geladen …',null);
          }
          else {zeigeStand('Wieder verbunden · Projekt und Auswahl erhalten · laufende Aufträge werden abgeglichen.',null);planKlangSichern();}
        }).catch(e=>{if(folge!==verbindungsFolge)return;zeigeStand(`Wieder verbunden · Kontextprüfung offen: ${e.message}`,'error');wiederverbinden=false;fremd=true;})
          .finally(()=>{if(folge===verbindungsFolge){kontextPrueft=false;zeichneSteuerung();}});
      }
      // Der Schnitt kann aus einem zweiten Fenster neue Pads auflegen.
      // Erst nach passendem Engine-Bericht übernehmen; während einer Geste
      // bleiben die Notenentwürfe unangetastet und der Auftrag bleibt offen.
      if (sliceOffen && an && bereit && ziel===ort && feedback()==='idle' && !beschaeftigt) {
        const slices=sliceWunsch(ziel,true);
        if (slices) {
          sliceOffen=false;
          starte(async()=>{
            await slicesUebernehmen(ziel,slices);
            await liveAktivieren(false);
            zeigeStand(`${client.standInfo().name} · ${sliceSatz(slices.length)} · gesichert`,null);
          });
        }
      }
      if (!quellziel && !quellfehler && an && (istOffen() || deckWill) && !beschaeftigt && !aufnahme.zustand().offen && ziel!==ort && autoZiel!==ziel) {
        const draft=rasterStand();
        if (draft.entwurf || draft.pending || draft.geste) zeigeStand('Notenentwurf erhalten. Zum Adresswechsel „Neu laden“ wählen.');
        else { autoZiel=ziel; starte(()=>adresseOeffnen(ziel),{dokumentWechsel:true}); }
      }
      // Ein verborgenes Studio braucht kein Bild: Gebunden wird weiter, gezeichnet
      // nicht. Wird die Fläche sichtbar, meldet ihr Beobachter es, und das nächste volle
      // Bild holt alles nach.
      const sichtbar=!!istOffen();
      if (bereit && !beschaeftigt && ziel===ort) binden(false,sichtbar);
      // Die Frist der Studioaufnahme ist Logik, kein Bild: Sie läuft auch
      // verborgen. Einmal beim Verbergen (und ganz am Anfang) zeichnet die
      // Steuerung noch, damit Sperren wie `inert` den letzten Stand tragen.
      if (sichtbar && warSichtbar!==true) teileMerk=plaetzeMerk=null;
      if (sichtbar || warSichtbar!==sichtbar) zeichneSteuerung(); else aufnahme.pruefen(jetzt());
      warSichtbar=sichtbar;
      kontextMelden();
      if (!sichtbar) return;
      startpunktZeigen();
      kopfZeichnen(s);
    },
    /** Das schlanke Bild: nur Köpfe und Laufband, keine Steuerung, keine Bindung. */
    zeichneKopf(s) { if (istOffen()) kopfZeichnen(s); },
    /** Ob das Studio zu sehen ist und eine Zeitlinie spielt: Dann zeichnet das Pult jedes Bild (`pult-bildart.js`), nach
     * ihrem Ende noch eines, das die Anzeige ausschaltet. */
    spielt() { return !!istOffen() && (zeitlinieGezeigt || zeitlinieLaeuft()); },
    ereignis(e) {
      aufnahme.ereignis(e);
      if (e.seqAufnahme?.sessionId===sitzung()) {
        rasterAufnahmeAn=!!e.seqAufnahme.an;
        if (rasterAufnahmeAn) aufnahme.unterbrechen('Die Rasteraufnahme wurde eingeschaltet · Studioentwurf erhalten.');
      }
      if (e.type==='hello') { verbindungReset(); return; }
      if (e.type==='status') {
        // Vor dem ersten Öffnen gilt die Zieladresse: Sonst hätte ein schon
        // laufender Plan keinen Messpunkt, wenn die frische Seite an ihn anbindet.
        const seq=ort??(()=>{try{return zielAdresse();}catch{return null;}})();
        const adresseNr=seq==='global'?255:seq?.charCodeAt(0)-97;
        const p=e.seqPositionen?.find(p=>p.adresse===adresseNr
          && p.streamEpoche===laufBindung?.streamEpoche
          && p.zeitlinienEpoche===laufBindung?.zeitlinienEpoche);
        liveAnzeige.bericht(e,jetzt()); kreis.bericht();
        if (spielend && Number.isFinite(p?.position?.tick)) letzterTick=p.position.tick;
        tonMelden(e.audio);
        aufnahmePunkt=p??null;aufnahmePunktZeit=jetzt();
        // Wer mitspielt, meint, was er hört, nicht, was die Engine schon gerechnet hat.
        aufnahme.messen(aufnahmePunkt,aufnahmePunktZeit,liveAnzeige.hoerzeit(p,aufnahmePunktZeit));
        return;
      }
      // Die Frist eines Renders hängt am Fortschritt seines Exports: Die Engine nennt die
      // Exportnummer beim Start; jeder Fortschritt dieser Nummer startet die Funkstille-Frist neu.
      if (e.type==='exportGestartet' && e.sitzung===sitzung()) {
        const w=quittungen.get(e.auftrag);
        if (w?.wache) w.exportId=e.exportId;
      }
      if (e.type==='exportFortschritt' && Number.isFinite(e.exportId)) {
        for (const w of quittungen.values()) if (w.wache && w.exportId===e.exportId) w.wache();
      }
      // Eine fremde Sitzung darf dieselbe Befehlsnummer verwenden.
      const q=!Number.isFinite(e.sessionId)||e.sessionId===sitzung()?quittungen.get(e.id):null;
      const eventAdresse=e.type==='seqZeitlinie'
        ? (e.adresse===255?'global':String.fromCharCode(97+e.adresse)) : null;
      const revision=Number.isSafeInteger(e.transportRevision)?e.transportRevision:null;
      const aktuell=eventAdresse!==null && (revision===null || revision>=(laufRevisionen.get(eventAdresse)??0));
      if (aktuell && revision!==null) laufRevisionen.set(eventAdresse,revision);
      // Der Stand jeder Adresse, nicht nur der offenen: Ein Wechsel dorthin findet die Anzeige fertig vor.
      if (aktuell) { laufMeldungen.set(eventAdresse,e); dokumentMelden(); liveAnzeige.meldung(eventAdresse,e,jetzt()); kreis.bericht(); }
      if (aktuell && (eventAdresse===ort || (!bereit && eventAdresse===zielAdresse()))) {
        if (aufnahme.zustand().an && (!e.spielend || e.projekt!==liveProjekt
            || e.streamEpoche!==laufBindung?.streamEpoche || e.zeitlinienEpoche!==laufBindung?.zeitlinienEpoche)) {
          aufnahme.unterbrechen('Der laufende Plan wurde geändert · Aufnahme als Entwurf erhalten.');
        }
        const lief=spielend, stueck=liveProjekt;
        laufUebernehmen(eventAdresse); laufAufnehmen();
        if (spielend) weiter=null;
        else if (lief) { if (e.sessionId===0 || ton?.weg) weiterMerken(stueck); else letzterTick=null; }
        // Spielt jetzt diese Fassung dieses Projekts, ist ein früherer Aktivierungsfehler behoben.
        const offenInfo=client.standInfo();
        if (aktivFehler && e.aktiv && e.projekt===offenInfo?.name && e.revision===offenInfo?.revision) aktivFehler=null;
        zeichneSteuerung();
        const name=client.standInfo()?.name;
        if (bereit && e.aktiv && e.projekt && e.projekt!==name) {
          zeigeStand(`${name} · live: ${e.projekt}`);
        }
      }
      if (q && (e.type===q.antworttyp||e.type==='error')) {
        clearTimeout(q.timeout);quittungen.delete(e.id);
        if (e.type==='error') q.reject(Object.assign(Error(e.message??'Notenplan abgelehnt.'),{code:e.code??null}));
        else if (e.type==='seqZeitlinie' && eventAdresse!==q.adresse) q.reject(Error('Die Engine hat eine andere Sequenzeradresse bestätigt.'));
        else q.resolve(e);
      }
      const s=client.standInfo();
      if (e.type==='projektGeschrieben' && bereit && e.projekt===s?.name
          && !(Number.isFinite(e.sessionId) && e.sessionId===sitzung()) && e.revision!==s.revision) {
        // Erst ein widersprüchliches Feld sperrt, kein fremdes Ereignis allein.
        schreibweg.fremdGeschrieben({revision:e.revision});
        if (!nachlesen.offen()) verlaufDavor=client.roh()?.verlauf??null;
        if (!nachlesen.melde()) zeigeStand(`${s.name} · extern geändert · nächster Griff vergleicht die Felder`);
        zeichneSteuerung();
      }
    },
  };
}
