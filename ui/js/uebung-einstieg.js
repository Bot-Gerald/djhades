import { symbol } from './symbole.js';

const SCHNITT_SCHRITTE = [
  { titel: 'Aufnahme bereitstellen', text: 'Ziehe eine Aufnahme oder einen Bibliothekstreffer auf eine Spur. Ergebnis: Eine Welle liegt in der Übungskopie.', ziel: '#schnitt-suche', aktion: 'Zur Bibliothek' },
  { titel: 'Clip auswählen', text: 'Klicke den Clip an. Strg fügt weitere hinzu. Ergebnis: Nur die gewünschten Clips sind markiert.', ziel: '#schnitt-flaeche', aktion: 'Zur Zeitachse' },
  { titel: 'An der Einfügestelle teilen', text: 'Klicke in den Clip: Die blaue Linie ist die Einfügestelle. Wähle als Wirkbereich „Auswahl“ und drücke „Teilen“ (S oder T). Ergebnis: Zwei Teile bleiben an derselben Stelle.', ziel: '#schnitt-teilen', aktion: 'Zum Teilen' },
  { titel: 'Rand kürzen', text: 'Ziehe den rechten Rand eines Teils nach innen. Für einen kleinen Clip zuerst auf die Auswahl zoomen (Umschalt+Z). Ergebnis: Nur sein Ende wird kürzer.', ziel: '[data-band="zoomAuswahl"]', aktion: 'Zur Auswahl zoomen' },
  { titel: 'Zurücknehmen', text: 'Nimm die letzte Änderung zurück (Strg+Z). Ergebnis: Der gekürzte Teil hat wieder seine vorige Länge.', ziel: '[data-band="rueckgaengig"]', aktion: 'Zu Rückgängig' },
  { titel: 'Als Datei ausgeben', text: 'Öffne den Export, wähle den Umfang und starte ihn. Ergebnis: Erst die bestätigte Ausgabe ist die fertige Datei.', ziel: '#schnitt-rendern', aktion: 'Zum Export' },
];
export const UEBERGANG_SCHRITTE = [
  { titel: 'Zwei Tracks laden', text: 'Suche in der Bibliothek und lade die zwei gewünschten Tracks mit den Deckknöpfen nach A und B. Ergebnis: Beide Decks zeigen Namen und Wellen.', ziel: 'bibliothek', aktion: 'Zur Bibliothek' },
  { titel: 'Tempo prüfen', text: 'Vergleiche die angezeigten BPM. Passe das Tempo von Deck B an oder nutze dessen Sync. Ergebnis: Beide Tempoanzeigen passen zur beabsichtigten Mischung.', ziel: 'tempo', aktion: 'Zum Tempo von B' },
  { titel: 'Crossfader zuordnen', text: 'Wähle im Kanalzug für Deck A die Seite A und für Deck B die Seite B. Ergebnis: Die Zuordnung ist an beiden Decks ablesbar.', ziel: 'route', aktion: 'Zur Zuordnung' },
  { titel: 'Pegel prüfen', text: 'Starte die Decks bewusst und prüfe die Pegel. Nimm Trim zurück, wenn der Eingangspegel zu hoch wird. Ergebnis: Die Kanalpegel bleiben unter Übersteuerung.', ziel: 'trim', aktion: 'Zum Trim' },
  { titel: 'Übergang fahren', text: 'Fahre den Crossfader langsam von A nach B. Ergebnis: Die gemeldete Position und die Mischung folgen. Die Signalübersicht zeigt den Weg zum Master.', ziel: 'crossfader', aktion: 'Zum Crossfader' },
  { titel: 'Aufnehmen', text: 'Wähle Master als Aufnahmequelle, starte die Aufnahme und fahre den Übergang erneut. Stoppe danach die Aufnahme. Ergebnis: Die bestätigte Aufnahmedatei kann im Schnitt weiterbearbeitet werden.', ziel: 'aufnahme', aktion: 'Zur Aufnahme' },
];

/** Eine kompakte Schrittkarte. */
export function baueUebungsSchritte(wurzel, schritte, { bindung, fokus, beenden }) {
  const doc = wurzel.ownerDocument;
  let nr = 0;
  const zaehler = doc.createElement('p'); zaehler.className = 'uebung-nummer';
  const titel = doc.createElement('h3');
  const text = doc.createElement('p');
  const stand = doc.createElement('p'); stand.className = 'uebung-stand'; stand.setAttribute('role', 'status');
  const reihe = doc.createElement('div'); reihe.className = 'einstieg-aktionen';
  const werkzeug = doc.createElement('button'), vorher = doc.createElement('button'), weiter = doc.createElement('button'), ende = doc.createElement('button');
  for (const k of [werkzeug, vorher, weiter, ende]) { k.type = 'button'; k.className = 'knopf knopf-still knopf-schmal'; }
  werkzeug.classList.remove('knopf-still'); werkzeug.classList.add('knopf-vorrang'); werkzeug.dataset.uebungWerkzeug = '';
  vorher.textContent = 'Zurück\u2060'; weiter.textContent = 'Ergebnis gesehen · weiter'; ende.textContent = 'Übung beenden';
  weiter.dataset.uebungWeiter = ''; ende.dataset.uebungEnde = '';
  const rueck = doc.createElement('button'); rueck.type = 'button'; rueck.className = 'knopf knopf-still uebung-zurueck'; rueck.textContent = 'Zur Übung'; rueck.hidden = true; doc.body.append(rueck);
  let markiert = null;
  function entfernen() { markiert?.classList.remove('einst-suchziel'); markiert = null; rueck.hidden = true; }
  function pruefe() { const grund = bindung?.(); if (grund) { stand.textContent = grund; return false; } return true; }
  function zeichne() {
    zaehler.textContent = 'Schritt ' + (nr + 1) + ' von ' + schritte.length;
    titel.textContent = schritte[nr].titel; text.textContent = schritte[nr].text; werkzeug.textContent = schritte[nr].aktion;
    vorher.disabled = nr === 0; weiter.textContent = nr === schritte.length - 1 ? 'Ergebnis gesehen · abschließen' : 'Ergebnis gesehen · weiter';
  }
  werkzeug.addEventListener('click', () => {
    if (!pruefe()) return;
    const e = fokus(schritte[nr].ziel);
    if (!e) { stand.textContent = 'Dieses Ziel ist gerade nicht verfügbar. Folge zuerst dem Schritt darüber.'; return; }
    entfernen(); markiert = e; e.classList.add('einst-suchziel'); rueck.hidden = false;
  });
  rueck.addEventListener('click', () => { entfernen(); wurzel.closest('details')?.setAttribute('open', ''); wurzel.scrollIntoView({block:'center'}); werkzeug.focus({preventScroll:true}); });
  vorher.addEventListener('click', () => { if (!pruefe()) return; entfernen(); nr = Math.max(0,nr-1); zeichne(); });
  weiter.addEventListener('click', () => {
    if (!pruefe()) return;
    entfernen();
    if (nr === schritte.length - 1) { stand.textContent = 'Übung abgeschlossen. Deine Arbeit bleibt erhalten.'; weiter.disabled = true; return; }
    nr++; stand.textContent = ''; zeichne();
  });
  ende.addEventListener('click', () => { entfernen(); rueck.remove(); beenden?.(); });
  reihe.append(werkzeug, vorher, weiter, ende); wurzel.replaceChildren(zaehler,titel,text,reihe,stand); zeichne();
  wurzel.addEventListener('keydown', e => { if (['ArrowLeft','ArrowRight','ArrowUp','ArrowDown',' ','Enter'].includes(e.key)) e.stopPropagation(); });
}

export function ruesteSchnittEinstieg({ kopie, projektName, projektkarte }) {
  const vor = document.getElementById('schnitt-kuerzel-knopf'); if (!vor) return;
  // Ein Zeichen in der Kopfleiste, die Tafel fällt nach unten auf: dieselbe Form wie „Start und Übungen“ im Pult (`orte.css`).
  const details = document.createElement('details'); details.id = 'schnitt-einstieg'; details.className = 'einstieg schnitt-einstieg';
  const summary = document.createElement('summary');
  summary.append(symbol('ideen', 16));
  summary.setAttribute('aria-label', 'Schneiden und Mischen üben');
  summary.title = 'Üben: Schneiden und Mischen mit deinem Material, in einer eigenen Projektkopie';
  const inhalt = document.createElement('div'); inhalt.className = 'einstieg-inhalt';
  const info = document.createElement('p'); info.textContent = 'Mit deinem Material in einer eigenen Projektkopie. Das Ausgangsprojekt bleibt erhalten.';
  const label = document.createElement('label'); label.textContent = 'Übung';
  const wahl = document.createElement('select'); wahl.id = 'schnitt-uebung-art';
  for (const [id,t] of [['schnitt','Aufnahme in sechs Schritten schneiden'],['uebergang','Übergang mit zwei Decks']]) { const o=document.createElement('option');o.value=id;o.textContent=t;wahl.append(o); }
  label.append(wahl);
  const start = document.createElement('button');start.type='button';start.id='schnitt-uebung-start';start.className='knopf knopf-vorrang knopf-schmal';start.textContent='Übungskopie anlegen';
  const stand = document.createElement('p');stand.id='schnitt-uebung-stand';stand.className='uebung-stand';stand.setAttribute('role','status');
  const karte = document.createElement('div');karte.className='uebung-schritte';
  start.addEventListener('click',async()=>{
    start.disabled=true;wahl.disabled=true;stand.textContent='Projektkopie wird vorbereitet …';
    const art=wahl.value;
    let r;try{r=await kopie(art)}catch(e){r={ok:false,grund:e.message}}
    start.disabled=false;wahl.disabled=false;
    if(!r.ok){stand.textContent=r.grund;if(!projektName())projektkarte();return;}
    stand.textContent='Übungskopie: '+r.kopie;
    start.hidden=true;label.hidden=true;info.hidden=true;
    if(art==='uebergang'){
      const p=document.createElement('p');p.textContent='Die Übungskopie ist geöffnet. Im Pult wirken Regler und Transport live auf die dort geladenen Decks.';
      const a=document.createElement('a');a.className='knopf knopf-vorrang knopf-schmal';a.id='schnitt-uebung-pult';a.href='./index.html?uebung=uebergang&projekt='+encodeURIComponent(r.kopie);a.target='_top';a.textContent='Zur Deck-Übung';karte.replaceChildren(p,a);return;
    }
    baueUebungsSchritte(karte,SCHNITT_SCHRITTE,{
      bindung:()=>projektName()===r.kopie?'':'Das Projekt wurde gewechselt. Für dieses Projekt zuerst eine neue Übungskopie anlegen.',
      fokus:sel=>{
        const e=document.querySelector(sel);if(!e)return null;
        for(let p=e.parentElement;p;p=p.parentElement)if(p.tagName==='DETAILS')p.open=true;
        const ziel=e.disabled?e.parentElement:e;
        if(ziel.tabIndex<0)ziel.tabIndex=-1;
        ziel.scrollIntoView({block:'center',inline:'nearest'});ziel.focus({preventScroll:true});return ziel;
      },
      beenden:()=>{karte.replaceChildren();start.hidden=false;label.hidden=false;info.hidden=false;stand.textContent='Die Übungskopie bleibt geöffnet.';start.focus();},
    });
  });
  inhalt.append(info,label,start,stand,karte);details.append(summary,inhalt);vor.before(details);
  if(location.hash==='#schnitt-einstieg'){details.open=true;summary.focus();}
}
