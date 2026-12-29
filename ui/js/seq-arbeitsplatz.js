/**
 * Sequenzer-Arbeitsplatz. Vorhandene Regler behalten ihre Hörer und
 * Engine-Adresse. Kein zweiter Klang- oder Musterzustand.
 */
import { ruesteSeqProjektEditor } from './seq-editor-projekt.js';
import { klaengeReiter, klangSuche } from './seq-klangbrowser.js';
import { familie } from './klang-liste.js';
import { ruesteSeqAusgeben } from './seq-ausgeben.js';
import { ruesteSeqObjektaktionen } from './seq-objektaktionen.js';
import { beobachteEreignisse } from './websocket.js';
import { symbol } from './symbole.js';
import { seqSperrHinweis } from './seq-sperrhinweis.js';
import { seqQuellzielAusUrl, seqQuellzielPruefen, SEQ_QUELLKANAL } from './seq-herkunft.js';
import { ortText } from './seq-ort.js';
import { zeigeMenue, zuVorgabe, gruppenZuLesen, gruppenZuMerken, geraeteListe, geraetBild, geraetKatalogFront } from './seq-geraete-rack.js';
import { ruesteDrehregler, zeichneDrehregler } from './drehregler.js';
import { ruesteFahrtAufnahme } from './fahrt-aufnahme.js';
import { ruesteRueckschau } from './rueckschau-band.js';
import { fahrtRegler } from './seq-fahrtbahn.js';
import { ruesteReglerMenue } from './regler-menue.js';
import { toeneKarte } from './toene-an-muster.js';
import { wortstapel, schieber, strecker } from './leichte-anzeige.js';
import { pegelFall } from './seq-mixer-modell.js';
import { pegelmessung } from './seq-pegelmessung.js';
import { ruesteHoerpegel } from './seq-hoerpegel.js';
import { sichtbarePresets, werkPreset } from './geraet-katalog.js';
import { eigenerKlang, traegtMusterKlang } from './geraet-musterklang.js';
import { ruesteDock } from './seq-dock.js';
import { ruesteBesetzung } from './seq-besetzung.js';
import { geraetReiter } from './seq-dock-geraet.js';
import { ruesteEinfachFront } from './geraet-front-einfach.js';
import { dockReiterAnmelden } from './seq-dock-register.js';
import { aufbauOeffnen } from './noten-aufbau.js';
import { kachelMaler, spurFarben } from './muster-bild.js';
import { seqBesitzer, seqProjektAnzeige } from './seq-projekt.js';
import { SEQ_MAX_STIMMEN } from './protocol.js';
import { wuerfeAnschliessen } from './spur-wuerfe.js';
import { tipptHier } from './tastenrecht.js';
import { dropAn, dropFlaeche } from './drop-flaeche.js';
import { geraetKurz, tonStand } from './seq-tonwechsel.js';
import { erstelleWechselwahl } from './seq-wechselwahl.js';
import { ruesteSpurEinwurf } from './spur-einwurf.js';
import { imLeerlauf } from './leerlauf.js';
import { orteDerSeite } from './orte.js';

/**
 * Ein Knopf im HADES-Look: Symbol aus dem eigenen Satz und ein kurzes Wort. Ohne
 * Wort trägt `aria-label` die Bedeutung.
 */
function mitSymbol(knopf, name, wort, label = '') {
  // Ohne SVG-fähiges Dokument (Modellproben) bleibt das Wort des Knopfes stehen.
  if (!knopf || typeof document.createElementNS !== 'function') return;
  const bild = symbol(name, 16);
  knopf.replaceChildren(bild, ...(wort ? [Object.assign(document.createElement('span'), {textContent:wort})] : []));
  knopf.classList.add('seq-symbolknopf');
  if (!wort) knopf.dataset.nurSymbol = 'true';
  if (label) knopf.setAttribute('aria-label', label);
}

/** Die Familien, mit denen ein Stück beginnt: Ihre Zeichen stehen unter der letzten Spur, solange noch kein Gerät da ist. */
const NEUE_SPUR = ['trommeln', 'bass', 'synth', 'flaechen', 'stimme'], KLANGFAMILIE_SCHLUESSEL = 'hades-seq-klangfamilie';
/** Ansichten, die ein Reiter des Docks in voller Höhe sind. */
const IM_DOCK = new Set(['noten', 'ablauf', 'mixer']);

/** Eine Klappe der Kopfzeile: ein Knopf und eine Fläche darunter, die über dem Raster liegt und nichts schiebt. Ein
 * Klick daneben, Escape und der Fokus anderswo schließen sie. */
function kopfklappe(knopf, flaeche, { klasse = '', name = '' } = {}) {
  const huelle = document.createElement('span'); huelle.className = `seq-kopfklappe ${klasse}`.trim();
  flaeche.classList.add('seq-kopfklappe-flaeche'); flaeche.hidden = true;
  flaeche.setAttribute('role', 'group'); if (name) flaeche.setAttribute('aria-label', name);
  knopf.setAttribute('aria-expanded', 'false'); knopf.setAttribute('aria-haspopup', 'true');
  huelle.append(knopf, flaeche);
  const zu = (zumKnopf = false) => {
    if (flaeche.hidden) return;
    flaeche.hidden = true; knopf.setAttribute('aria-expanded', 'false');
    if (zumKnopf) knopf.focus({preventScroll: true});
  };
  const auf = () => { flaeche.hidden = false; knopf.setAttribute('aria-expanded', 'true'); };
  knopf.addEventListener('click', () => (flaeche.hidden ? auf() : zu()));
  document.addEventListener?.('pointerdown', e => { if (!flaeche.hidden && !huelle.contains(e.target)) zu(); }, true);
  huelle.addEventListener('keydown', e => {
    if (e.key !== 'Escape' || flaeche.hidden || e.defaultPrevented) return;
    e.preventDefault(); e.stopPropagation(); zu(true);
  });
  huelle.addEventListener('focusout', e => { if (!flaeche.hidden && e.relatedTarget && !huelle.contains(e.relatedTarget)) zu(); });
  return {huelle, knopf, flaeche, auf, zu};
}

export function ruesteSeqArbeitsplatz({ stimmen, spurTeile, waehleStimme, zurueckZumPult, projekt, ausgeben = null, klaviatur: klaviaturHaken = null, pegelMuster = null, sampleWahl = null, sampleAuf = null, aufnahme = null, hoerpegel = null }) {
  const karte = document.querySelector('#tafel-sequenzer > section');
  if (!karte) return null;
  const tafel = karte.parentElement;
  const finde = s => karte.querySelector(s);
  const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className: klasse, textContent: text});
  const schiebe = (ziel, ...selektoren) => {
    for (const s of selektoren) { const el = finde(s); if (el) ziel.append(el); }
  };
  const kopf = finde('.seq-kopf');
  const plaetze = finde('.seq-plaetze'), stimmenzahl = finde('.seq-stimmenzahl'), wechselwahl = erstelleWechselwahl();
  const klaviatur=finde('#seq-klaviatur-huelle');
  const ausgabe = finde('#seq-ziel')?.closest('label');
  const fxKlappe = finde('.seq-fx-details');
  const fx = fxKlappe?.querySelector('.klappe-tafel');
  const leiste = baue('header', 'seq-werkleiste'); leiste.dataset.kopf = 'eins';
  const engineStand = baue('span', 'seq-engine-stand', 'Audio wird geprüft');
  engineStand.setAttribute('role', 'status'); engineStand.dataset.wort = 'Audio wird geprüft';
  // Zwei Wege ins Studio. Der eine führt über die Panelverwaltung (Reiter unter dem
  // Pult, Panelmenü, gespeicherte Anordnung): Die Tafel wird sichtbar, und das
  // Studio legt sich darüber. Der andere kommt aus der Kopfleiste und fasst die
  // Anordnung nicht an.
  const imBlick = () => Boolean(document.body?.dataset?.vollansicht);
  function oeffneStudio({fest=false,fokus=false}={}) {
    // Im Blick bleibt der automatische Panelweg eine Kachel; der bewusste Kopfleistenweg darf das Studio zeigen.
    if (!fest && imBlick()) return;
    if (fest) tafel.classList.add('seq-studio-fest');
    tafel.classList.add('seq-studio-offen');
    meldeArbeitsbereich(); sichtWunsch=true; sichtRunden=0; sichtGestellt=''; stelleSichtHer();
    // Der Fokus geht mit ins Studio, auf den Reiter der offenen Ansicht: Der
    // Knopf, der es geöffnet hat, liegt jetzt unter der Fläche.
    if (fokus) knoepfe.get(karte.dataset.ansicht)?.focus({preventScroll:true});
  }
  /** Der Reiter „Pult“ und Strg + Punkt. Ein Notenentwurf hält das Studio offen, ein laufendes Laden nicht. */
  function verlassen() {
    if (editor && !editor.darfWechseln({zumPult:true})) return false;
    const fest=tafel.classList.contains('seq-studio-fest');
    merkeSicht();
    tafel.classList.remove('seq-studio-offen','seq-studio-fest');
    // Sofort und nicht erst über den Beobachter: Solange die Wurzel das Studio meldet, ist das Pult unsichtbar und nimmt keinen Fokus an.
    meldeArbeitsbereich(); studioformMelden();
    zurueckZumPult?.({fest});
    return true;
  }
  document.getElementById('reiter-sequenzer')?.addEventListener('click',()=>oeffneStudio());
  // Auch das Panelmenü kann die Tafel öffnen. Die Sichtbarkeit selbst
  // bleibt ausschließlich bei panels.js; hier folgt nur die Studioform.
  let warSichtbar=!tafel.hidden&&!tafel.classList.contains('panel-aus');
  const sichtbeobachter=new MutationObserver(()=>{
    const sichtbar=!tafel.hidden&&!tafel.classList.contains('panel-aus');
    if(sichtbar&&!warSichtbar)oeffneStudio();
    warSichtbar=sichtbar;
  });
  sichtbeobachter.observe(tafel,{attributes:true,attributeFilter:['hidden','class']});
  // War das Studio beim Eintritt in den Blick offen, tritt es für dessen
  // Dauer zurück und kehrt danach zurück, wenn die Tafel noch sichtbar ist.
  let studioVorBlick = false;
  const blickbeobachter = new MutationObserver(() => {
    if (imBlick()) {
      if (tafel.classList.contains('seq-studio-offen') && !tafel.classList.contains('seq-studio-fest')) { studioVorBlick = true; tafel.classList.remove('seq-studio-offen'); }
      return;
    }
    if (!studioVorBlick) return;
    studioVorBlick = false;
    if (!tafel.hidden && !tafel.classList.contains('panel-aus')) oeffneStudio();
  });
  if (document.body) blickbeobachter.observe(document.body, {attributes:true, attributeFilter:['data-vollansicht']});
  // Welcher Arbeitsbereich vorn liegt, steht am <body>: `data-arbeitsbereich` ist
  // „sequenzer“, solange das Studio die Fläche hat, sonst „pult“. Proben und Agenten
  // lesen diese Kennung, statt aus Klassen, `hidden` und Rollstand zu raten — im Weg
  // über die Kopfleiste trägt die Tafel das `hidden` ihrer Anordnung weiter und ist
  // trotzdem zu sehen.
  function studioOffen() {
    return tafel.classList.contains('seq-studio-offen') && (tafel.classList.contains('seq-studio-fest')
      || (!tafel.hidden && !tafel.classList.contains('panel-aus')));
  }
  function meldeArbeitsbereich() {
    // Liegt der Schnitt davor, sagt es `orte.js`.
    const soll = document.documentElement?.hasAttribute?.('data-schnitt-vorn') ? 'schnitt' : studioOffen() ? 'sequenzer' : 'pult', body = document.body;
    if (body?.dataset && body.dataset.arbeitsbereich !== soll) body.dataset.arbeitsbereich = soll;
  }
  // Ein eigener Beobachter, damit der Wiederöffner darüber unverändert bleibt.
  new MutationObserver(meldeArbeitsbereich).observe(tafel,{attributes:true,attributeFilter:['hidden','class']});
  meldeArbeitsbereich();
  // Die Studioform als Attribut der Wurzel.
  const studioformMelden = () => {
    const wurzel = document.documentElement;
    if (!wurzel?.toggleAttribute) return;
    const offen = studioOffen();
    // „kommt“ hat index.html gesetzt: Der Start führt ins Studio. Bis die Seite steht, bleibt das Pult darunter still.
    if (wurzel.getAttribute('data-studio-offen') === 'kommt') {
      if (offen) wurzel.setAttribute('data-studio-offen', '');
      else if (document.body.dataset.bereit !== 'ja') return;
    }
    if (wurzel.hasAttribute('data-studio-offen') !== offen) wurzel.toggleAttribute('data-studio-offen', offen);
  };
  new MutationObserver(studioformMelden).observe(tafel, {attributes:true, attributeFilter:['hidden','class']});
  studioformMelden();
  const musterleiste = baue('div', 'seq-musterleiste');
  const arbeitsraum = baue('div', 'seq-arbeitsraum');
  const spuren = baue('div', 'seq-spuren');
  spuren.setAttribute('aria-label', 'Instrument der gewählten Spur');
  const mitte = baue('div', 'seq-editor');
  // Die Regler der Spur (`kanalHost`) stehen im Dock, Reiter „Gerät“, ihre Klänge daneben im Reiter „Klänge“. Was die
  // Engine bei einer Gerätestimme nicht auswertet oder doppelt führt (Klangfeld, Sample, zweiter Pegel, „Klang formen“,
  // Sample-Stimmung), verbirgt dort die Kennung `data-geraetspur` (seq-dock.css).
  const kanalHost=baue('div','seq-kanalregler'), dockKanalkopf=baue('div','dock-kanalkopf'), dockTitel=baue('span','dock-kanalname');
  dockKanalkopf.append(dockTitel);
  /** Gerät, Rolle, Farbe und Bild einer Gerätespur, sonst null. */
  function geraetDerSpur(nr) {
    const t = editor?.geraetVonSpur?.(nr) ?? null;
    if (!t) return null;
    const artInfo = katalog?.geraetearten?.find(a => a.art === t.geraet.art) ?? null;
    const rollenName = artInfo?.rollen?.find(r => r.rolle === t.rolle)?.anzeigename ?? t.spur?.name ?? t.rolle;
    // Das Bild nach der Front des Katalogs: Lethe ist `geraetsynth`, nicht die Trommelmaschine.
    const front = geraetKatalogFront(t.geraet, katalog);
    const rollen = artInfo?.rollen?.length ?? t.geraet.rollen?.length ?? 0;
    return {t, rollenName, name: t.geraet.name, art: t.geraet.art, farbe: artInfo?.farbe ?? null,
      symbol: geraetBild(front, t.geraet.art), einzeln: rollen === 1};
  }
  /** Der Name einer Spur, wie ihn auch das Raster zeigt: „Kerberos · Snare“, bei einem Gerät mit einer Rolle nur „Lethe“. */
  function spurName(nr) {
    const g = geraetDerSpur(nr);
    return (g ? (g.einzeln ? g.name : `${g.name} · ${g.rollenName}`) : '') || editor?.kanalName?.(nr)
      || (spurKarten[nr] && klangwahl(nr))?.selectedOptions?.[0]?.textContent || letzterStatus?.klaenge?.[nr]
      || stimmen[nr]?.name || 'Klang';
  }
  kanalHost.append(spuren);
  const navigation = baue('div', 'seq-ansichten');
  navigation.setAttribute('role', 'tablist');
  navigation.setAttribute('aria-label', 'Sequenzeransicht');
  const inhalt = baue('div', 'seq-ansicht-inhalt');
  const ladebereich = baue('div', 'seq-ladebereich');
  ladebereich.setAttribute('role', 'status');
  const ladetitel = baue('h3', '', 'Sequenzer wird vorbereitet');
  const lademeldung = baue('p', '', 'Verbindung und Notenprojekt werden geladen.');
  const ladehilfe = baue('p', 'seq-ladehilfe', 'Oben links am Projektnamen ein Projekt öffnen.');
  const ladeOeffnen = baue('button', 'knopf seq-lade-oeffnen', 'Projekt öffnen'); ladeOeffnen.type = 'button';
  mitSymbol(ladeOeffnen, 'ordner', 'Projekt öffnen');
  ladebereich.append(ladetitel, lademeldung, ladehilfe, ladeOeffnen);
  inhalt.hidden = true;
  inhalt.inert = true;
  const ansichten = new Map(), knoepfe = new Map();
  // „Ausgeben“ ist der vierte Reiter: der Beat als Datei und aufs Deck. Noten und Mixer sind keine eigenen Seiten: Ihr
  // Knopf zeigt den Reiter des Docks über die ganze Höhe.
  for (const [id, name, zeichen] of [['beat','Raster','sequenzer'], ['noten','Noten','noten'], ['ablauf','Ablauf','ablauf'],
    ['mixer','Mixer','mixer'], ['arrangement','Abschnitte','abschnitt'], ['ausgeben','Ausgeben','export']]) {
    const knopf = baue('button', 'seq-ansicht-knopf', typeof document.createElementNS === 'function' ? '' : name);
    if (typeof document.createElementNS === 'function') knopf.append(symbol(zeichen, 16), baue('span', '', name));
    knopf.type = 'button';
    knopf.id = `seq-ansicht-${id}`;
    const satz = IM_DOCK.has(id) ? `${name} in voller Höhe` : name;
    if (IM_DOCK.has(id)) knopf.dataset.imDock = 'true';
    knopf.setAttribute('role', 'tab');
    knopf.setAttribute('aria-controls', `seq-seite-${IM_DOCK.has(id) ? 'beat' : id}`);
    knopf.setAttribute('aria-label', satz);
    knopf.dataset.hinweis = satz;
    knopf.addEventListener('click', () => waehleAnsicht(id));
    if (id === 'arrangement') knopf.hidden = true;
    navigation.append(knopf);
    knoepfe.set(id, knopf);
    const seite = baue('section', 'seq-ansicht');
    seite.id = `seq-seite-${id}`;
    seite.setAttribute('role', 'tabpanel');
    seite.setAttribute('aria-labelledby', knopf.id);
    ansichten.set(id, seite);
    inhalt.append(seite);
  }
  // Über allen Ansichten derselbe Kontext und ein gezielter Rückweg zur
  // Spur. Kein Fokuswechsel bei einer entfernten Wahl über MCP.
  const spurKontext = baue('button', 'seq-ansicht-knopf seq-spurkontext');
  spurKontext.type = 'button';
  spurKontext.setAttribute('aria-label', 'Gewählte Stimme zeigen');
  // Bild `ansicht` und die Spurnummer statt „Spur 04 zeigen“; der Satz steht im aria-label und im Hinweis
  // beim Zeigen. Ohne SVG-fähiges Dokument (Modellproben) bleibt der Satz das Wort.
  const spurKontextNr = baue('span', 'seq-spurkontext-nr');
  if (typeof document.createElementNS === 'function') spurKontext.append(symbol('ansicht', 16), spurKontextNr);
  // Dass eine gewählte Spur im Bild steht, besorgt das Raster selbst (`rolleZu`).
  spurKontext.addEventListener('click', () => editor?.spurZeigen?.());
  const laufband = baue('div', 'seq-laufband'); laufband.setAttribute('aria-hidden', 'true');
  const laufreihe = baue('span', 'seq-laufband-reihe');
  const laufzellen = [];
  for (let nr = 0; nr < 16; nr++) {
    const z = baue('span', 'seq-laufband-zelle'); z.dataset.viertel = String(nr % 4 === 0);
    laufreihe.append(z); laufzellen.push(z);
  }
  laufband.append(laufreihe);
  // Die Positionszeile steht an der Stelle der Taktzahl des Laufbands: Muster, Takt und Schritt ab 1, der Tick ab 0. Im
  // Lauf folgt sie dem Kopf, sonst der Ansicht des Racks. Geschrieben wird nur bei neuem Schritt.
  const ortZeile = baue('span', 'seq-ort', '');
  ortZeile.dataset.ort = ''; ortZeile.id = 'seq-ort-satz'; ortZeile.hidden = true;
  const ortKurz = baue('span', 'seq-ort-kurz'), ortTakt = baue('span', 'seq-ort-kurz-takt', '1'), ortSchrittPlatz = baue('span', 'wortstapel seq-ort-kurz-schritt');
  ortKurz.setAttribute('role', 'img'); ortKurz.setAttribute('aria-labelledby', ortZeile.id);
  ortKurz.append(ortTakt, baue('span', '', '.'), ortSchrittPlatz);
  const ortSchritt = wortstapel(ortSchrittPlatz, '1');
  // Mitlaufen: Man soll verfolgen können, was gerade spielt. Ein Schalter für Rack und Piano Roll, neben dem
  // Laufband, das den Kopf über allen Reitern zeigt.
  const MITLAUFEN_SCHLUESSEL = 'hades-seq-mitlaufen';
  const mitlaufenWahl = baue('label', 'seq-mitlaufen schalter'), mitlaufenFeld = baue('input', '');
  mitlaufenFeld.type = 'checkbox'; mitlaufenFeld.id = 'seq-mitlaufen';
  mitlaufenFeld.setAttribute('aria-label', 'Mitlaufen: Rack und Piano Roll folgen dem Abspielkopf');
  try { mitlaufenFeld.checked = globalThis.localStorage?.getItem(MITLAUFEN_SCHLUESSEL) !== 'aus'; }
  catch { mitlaufenFeld.checked = true; } // Ohne Speicher gilt die Vorgabe: an.
  mitlaufenFeld.addEventListener('change', () => {
    try { globalThis.localStorage?.setItem(MITLAUFEN_SCHLUESSEL, mitlaufenFeld.checked ? 'an' : 'aus'); }
    catch {  }
  });
  // Ohne SVG-fähiges Dokument (Modellproben) bleibt das Wort.
  mitlaufenWahl.append(mitlaufenFeld, typeof document.createElementNS === 'function' ? symbol('mitlaufen', 16) : baue('span', '', 'Mitlaufen'));
  let laufSchritt = -1;
  function zeigeLauf(schritt) {
    const s = Number.isFinite(schritt) && schritt >= 0 ? Math.floor(schritt) : -1;
    if (s === laufSchritt) return;
    if (laufSchritt >= 0) laufzellen[laufSchritt % 16].dataset.an = 'false';
    laufSchritt = s;
    if (s >= 0) laufzellen[s % 16].dataset.an = 'true';
    laufband.dataset.laeuft = String(s >= 0);
  }
  // Die Tonhöhe in der Bildmitte gehört dem Arbeitsplatz, nicht dem einzelnen
  // Wechsel: Ein verborgenes Rollfenster hat die Höhe 0 und verliert seine
  // Rollstellung.
  let rollMitte = null, rollLinks = 0;
  /** Die Dockstufe vor „Noten“ oder „Mixer“ in voller Höhe, für den Rückweg. */
  let stufeVorNoten = null;
  /** Die Dockstufe vor „Ausgeben“: Die Seite hat dort die ganze Höhe, die Reiter bleiben als Leiste. */
  let stufeVorAusgeben = null;
  function waehleAnsicht(id, fokus = false) {
    if (editor && !editor.darfWechseln()) return;
    const vorher = karte.dataset.ansicht;
    ansichtWechselt = true;
    // Raster, Noten und Mixer teilen sich ein Blatt: Was sich ändert, ist die Höhe des Docks. Die übrigen Ansichten liegen
    // oben; steht das Dock auf „ganz“, macht es ihnen Platz.
    const blatt = IM_DOCK.has(id) ? 'beat' : id;
    for (const [name, seite] of ansichten) seite.hidden = name !== blatt;
    ansichtMelden(id);
    if (dock) {
      if (IM_DOCK.has(id)) {
        if (!IM_DOCK.has(vorher)) stufeVorNoten = stufeVorAusgeben && !dock.istAuf() ? stufeVorAusgeben : dock.stufe();
        dock.waehle(id); dock.setzeStufe('ganz', {merken: false});
      } else if (dock.stufe() === 'ganz') {
        dock.setzeStufe(stufeVorNoten && stufeVorNoten !== 'ganz' ? stufeVorNoten : 'klein', {merken: false});
        stufeVorNoten = null;
      }
      // Wer es hier selbst öffnet, behält es.
      if (id === 'ausgeben' && vorher !== 'ausgeben' && dock.istAuf()) {
        stufeVorAusgeben = dock.stufe(); dock.setzeStufe('zu', {merken: false});
      } else if (id !== 'ausgeben' && stufeVorAusgeben) {
        if (!dock.istAuf()) dock.setzeStufe(stufeVorAusgeben, {merken: false});
        stufeVorAusgeben = null;
      }
    }
    ansichtWechselt = false;
    if (fokus) (IM_DOCK.has(id) ? document.getElementById(`seq-dockreiter-${id}`) : knoepfe.get(id))?.focus();
  }
  /** Der Knopf „Abschnitte“ steht nur da, solange das Projekt welche hat. */
  let abschnittClips = null;
  function abschnitteKnopf() {
    const clips = editor?.schreibweg?.projekt?.()?.clips ?? null;
    if (clips === abschnittClips) return;
    abschnittClips = clips;
    const da = !!clips?.some(c => c.content?.kind === 'arrangement');
    knoepfe.get('arrangement').hidden = !da;
    if (!da && karte.dataset.ansicht === 'arrangement') waehleAnsicht('beat');
  }
  function ansichtMelden(id) {
    karte.dataset.ansicht = id;
    for (const [name, knopf] of knoepfe) {
      knopf.setAttribute('aria-selected', String(name === id));
      knopf.tabIndex = name === id ? 0 : -1;
    }
  }
  let dock = null, ansichtWechselt = false;
  let editor = null;
  /**
   * Öffnet „Klänge“ in einer Familie: der genannten, sonst der zuletzt benutzten, sonst beim Bass (Kick, Snare und HiHat
   * hat ein leeres Projekt schon).
   */
  let klangfamilie = 'bass';
  try { klangfamilie = familie(globalThis.localStorage?.getItem(KLANGFAMILIE_SCHLUESSEL))?.id ?? klangfamilie; } catch { /* Gesperrte Ablage: Bass. */ }
  function klaengeOeffnen(id = null) {
    if (!dock?.waehle('klaenge')) return;
    dock.flaeche.querySelector(`.kl-sicht-${id ?? klangfamilie}`)?.click();
  }
  function klangfamilieMerken(e) {
    const id = /(?:^|\s)kl-sicht-(\S+)/.exec(e.target?.closest?.('.kl-sicht')?.className ?? '')?.[1];
    if (!familie(id) || id === klangfamilie) return;
    klangfamilie = id;
    try { globalThis.localStorage?.setItem(KLANGFAMILIE_SCHLUESSEL, id); } catch {  }
  }
  // ── Beatgeräte
  // Katalog und Fensterebene kommen aus den Modulen der Gerätefenster. Sie werden nachgeladen: Fehlen sie (eine Fassung
  // ohne Geräte), bleibt das Studio, wie es ist, und der Knopf „Gerät“ sagt es in einem Satz.
  let katalog = null, ebene = null, ebeneProjekt = null;
  const geraeteRack = {
    katalog: () => katalog,
    istZu: (name, g) => { const z = gruppenZuLesen(name ?? '')[g.id]; return z === undefined ? zuVorgabe(g, katalog) : z; },
    umschalten: (name, g) => gruppenZuMerken(name ?? '', g.id, !geraeteRack.istZu(name, g)),
    fenster: (g, knopf) => fensterOeffnen(g, knopf),
    menue: (g, knopf) => gruppenMenue(g, knopf),
    spurMenue: (spur, knopf) => spurMenue(spur, knopf),
  };
  function fensterOeffnen(g, knopf) {
    if (ebene?.oeffne(g.id, knopf)) return;
    editorSatz(ebene ? `${g.name}: Fenster nicht geöffnet` : 'Die Gerätefenster fehlen in dieser Fassung');
  }
  const editorSatz = text => { const st = karte.querySelector('.seq-projektstand'); if (st) st.textContent = text; };
  /**
   * Die Tat eines Werkspresets aus dem Rack; trägt das Projekt einen Klang je Muster, gilt sie nur im bearbeiteten
   * Muster — wie im Gerätefenster.
   */
  function presetRumpf(g, kennung) {
    const rumpf = {tat: 'geraetPreset', geraet: g.id, quelle: 'werk', kennung};
    const muster = editor?.ort?.aktuell?.()?.musterId ?? null;
    if (muster && traegtMusterKlang(editor?.schreibweg?.projekt?.())) rumpf.muster = muster;
    return rumpf;
  }
  function gruppenMenue(g, knopf) {
    const art = katalog?.geraetearten?.find(a => a.art === g.art);
    // Auch unter einer früheren Kennung ist das aktive Preset dieses.
    const aktiv = g.preset?.quelle === 'werk' ? werkPreset(art, g.preset.kennung)?.kennung : g.preset?.kennung;
    const presets = sichtbarePresets(art, aktiv).map(pr => ({text: `Preset ${pr.name}${aktiv === pr.kennung ? ' (aktiv)' : ''}`,
      tat: () => void editor.geraetTat(presetRumpf(g, pr.kennung)).catch(() => {})}));
    zeigeMenue(knopf, [
      {text: 'Umbenennen', tat: () => umbenennen(knopf, knopf.closest('.seq-step-gruppe')?.querySelector('.seq-gruppe-titel'), g.name,
        name => ({tat: 'geraetUmbenennen', geraet: g.id, name}))},
      ...toeneEintrag(knopf, g.name, (g.rollen ?? []).map(r => r.spur).filter(Boolean)),
      ...presets,
      {text: 'Gerät auflösen, Spuren behalten', tat: () => void editor.geraetTat({tat: 'geraetEntfernen', geraet: g.id, spurenBehalten: true}).catch(() => {})},
      {text: 'Gerät mit Spuren entfernen', gefahr: true, tat: () => void editor.geraetTat({tat: 'geraetEntfernen', geraet: g.id, spurenBehalten: false}).catch(() => {})},
    ], {name: `Menü von ${g.name}`});
  }
  /** „Töne an andere Muster“ als Eintrag eines Menüs; ohne zweites Muster steht er nicht da. */
  function toeneEintrag(knopf, name, spuren) {
    const p = editor?.schreibweg?.projekt?.(), von = editor?.ort?.aktuell?.()?.musterId, ids = p?.globalSequencer?.state?.patternIds ?? [];
    if (!spuren.length || !ids.includes(von) || ids.length < 2) return [];
    return [{text: 'Töne an andere Muster …', tat: () => toeneKarte(knopf, {name, spuren, von, projekt: () => editor.schreibweg.projekt(), schreibe: lokal => editor.schreibweg.dokument(lokal), melde: editorSatz})}];
  }
  /**
   * Das Menü einer Spur ohne Gerät: Sie bekommt einen Namen oder geht, gleich wo sie steht. Eine Spur in einem Gerät
   * (`imGeraet`) heißt und geht mit ihm; ihr Menü führt zu ihren Noten.
   */
  function spurMenue(spur, knopf) {
    const schreibe = rumpf => editor.geraetTat({...rumpf, spur: spur.id}), toene = toeneEintrag(knopf, spur.name, [spur.id]);
    if (spur.imGeraet) { zeigeMenue(knopf, [{text: 'Noten öffnen', tat: spur.noten}, ...toene], {name: `Menü von ${spur.name}`}); return; }
    zeigeMenue(knopf, [
      {text: 'Umbenennen', tat: () => umbenennen(knopf, knopf.closest('.seq-step-zeile')?.querySelector('.seq-step-name'), spur.name,
        name => ({tat: 'seqSpurUmbenennen', spur: spur.id, name}))},
      ...toene,
      {text: 'Spur entfernen', gefahr: true, tat: () => void schreibe({tat: 'seqSpurEntfernen'})
        .then(q => editorSatz(`${q?.satz ?? `Spur ${spur.name} entfernt`} · Zurück holt sie wieder`), () => {})},
    ], {name: `Menü von ${spur.name}`});
  }
  /** Umbenennen an Ort und Stelle: Enter übernimmt (ein Rückgängig-Schritt), Escape lässt den Namen. `titel` ist das Element,
   * das dem Feld so lange weicht, `rumpf(name)` die Tat. */
  function umbenennen(knopf, titel, alt, rumpf) {
    if (!titel) return;
    const wort = titel.querySelector?.('.seq-step-instrument') ?? titel;
    const feld = baue('input', 'seq-gruppe-namensfeld'); feld.type = 'text'; feld.value = alt; feld.maxLength = 40;
    feld.setAttribute('aria-label', `Neuer Name für ${alt}, Enter übernimmt, Escape bricht ab`);
    titel.replaceWith(feld); feld.focus(); feld.select();
    let fertig = false;
    const ende = uebernehmen => {
      if (fertig) return; fertig = true;
      const name = feld.value.trim();
      feld.replaceWith(titel); knopf.focus({preventScroll: true});
      if (uebernehmen && name && name !== alt) {
        wort.textContent = name;
        void editor.geraetTat(rumpf(name)).catch(() => { wort.textContent = alt; });
      }
    };
    feld.addEventListener('keydown', e => {
      if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); ende(true); }
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); ende(false); }
    });
    feld.addEventListener('blur', () => ende(true));
  }
  const tokenText = () => { try { return encodeURIComponent(projekt.token?.() ?? ''); } catch { return ''; } };
  const holen = (adresse, o) => fetch(`${adresse}${adresse.includes('?') ? '&' : '?'}token=${tokenText()}`, o);
  const sende = w => projekt.senden?.(w);
  /** Die Ebene der Gerätefenster einhängen: einmal beim Aufbau, mit Schreibweg, Ort und Klaviatur. */
  async function geraeteLaden() {
    wuerfeAnschliessen({schreibweg: editor.schreibweg, sende, ort: editor.ort, stimme: () => projekt.stimme?.() ?? -1,
      besitzer: () => projekt.adresse?.() || 'global', karte});
    try {
      const [k, e] = await Promise.all([import('./geraet-katalog.js'), import('./geraet-fensterebene.js')]);
      const r = await k.ladeKatalog({holen});
      if (!r.ok) { geraeteSatz = r.satz; return; }
      katalog = r.katalog; geraeteSatz = ''; kachelNeu = true;
      ebene = e.erstelleFensterebene(karte, {katalog, schreibweg: editor.schreibweg, sende, ort: editor.ort,
        klaviatur: klaviaturHaken, ortText, holen, klangGeaendert: () => editor.klangGeaendert?.()});
      ebene.dockAn({wirt: dock.flaeche.querySelector('.dock-geraet-front'), naht: dock.naht,
        // „Gerät öffnen“ heißt jetzt: seine Spur wählen und den Reiter zeigen. Die erste Rolle, wenn keine genannt ist
        // und die gewählte Spur nicht schon zu diesem Gerät gehört.
        zeigen: (g, rolle) => {
          const da = editor.geraetVonSpur?.(projekt.stimme());
          const andere = (da?.geraet.id !== g.id || (rolle && da.rolle !== rolle)) && spurDerRolle(g, rolle, waehleGleich);
          dock.waehle('geraet'); if (!andere) dockFolgt(projekt.stimme(), true);
        },
        beiRolle: (g, rolle) => spurDerRolle(g, rolle, waehleGleich),
        beiFrei: () => dock.auswahl(projekt.stimme(), {neu: true})});
      ebeneProjekt = undefined;
      editor.klangGeaendert?.();
    } catch {
      geraeteSatz = 'Die Gerätefenster fehlen in dieser Fassung';
    }
  }
  let geraeteVersuch = null;
  const geraeteNachholen = () => { if (!ebene && !geraeteVersuch) geraeteVersuch = geraeteLaden().finally(() => { geraeteVersuch = null; }); };
  // ── Die Musterkacheln zeigen ihre Noten (muster-bild.js) ──
  // Gezeichnet wird bei neuem Projektstand, anderem Erscheinungsbild oder anderer Breite, in einer freien Minute des Browsers und
  // nie im Lauf eines Bildes, und nur die Kachel, deren Muster oder Farben neu sind: Wer nur ein anderes Muster wählt, malt keine.
  const kachelBilder = [], kachelKoepfe = [], kachelMalt = kachelMaler();
  let kachelMuster = [], kachelKlingt = -1;
  let kachelStand = null, kachelUhr = 0, kachelMass = 0, kachelNeu = true;
  const hellJetzt = () => document.documentElement?.dataset?.thema === 'hell';
  function kachelnZeichnen() {
    kachelUhr = 0; kachelNeu = false;
    const p = editor?.schreibweg?.projekt?.() ?? null; kachelStand = p;
    if (!kachelMass || !svgDa) return;
    if (!kachelBilder.length) for (const k of musterleiste.querySelectorAll('[data-platz]')) {
      const c = baue('canvas', 'seq-platz-noten'); c.setAttribute('aria-hidden', 'true'); k.append(c); kachelBilder.push(c);
      k.dataset.nr = String(kachelBilder.length);
      const strich = baue('span', 'seq-platz-kopf'); strich.setAttribute('aria-hidden', 'true'); k.append(strich); kachelKoepfe.push({strich, setze: schieber(strich)});
    }
    let muster = [], farben = new Map();
    try { if (p) { const b = seqBesitzer(p, studio.adresse()); muster = b.muster; farben = spurFarben(p, b.spuren, katalog); } } catch { /* ohne Sequenzer leer */ }
    kachelMuster = muster.map(m => (m ? {id: m.id, laenge: Math.max(1, m.length?.tick ?? 3840)} : null));
    let cs = null; const toene = new Map();
    const farbe = name => { cs ??= getComputedStyle(karte); if (!toene.has(name)) toene.set(name, cs.getPropertyValue(`--${name}`).trim() || cs.color); return toene.get(name); };
    kachelMalt(kachelBilder, muster, farben, p?.ppq ?? 960, {breite: kachelMass, hoehe: 24, dichte: globalThis.devicePixelRatio || 1, farbe}, hellJetzt() ? 'hell' : 'dunkel');
  }
  /** Im klingenden Muster läuft ein Strich mit: So steht oben immer, wie weit es ist, gleich, was unten offen liegt. */
  function kachelKopf() {
    const o = editor?.ort?.aktuell(), nr = o?.klingt && Number.isFinite(o.klingtTick) ? kachelMuster.findIndex(m => m?.id === o.klingt) : -1;
    if (nr !== kachelKlingt) {
      kachelKoepfe[kachelKlingt]?.strich.removeAttribute('data-da'); kachelKlingt = nr; if (kachelKoepfe[nr]) kachelKoepfe[nr].strich.dataset.da = 'true';
    }
    if (nr >= 0) kachelKoepfe[nr]?.setze(Math.round((o.klingtTick / kachelMuster[nr].laenge % 1) * kachelMass * 2) / 2);
  }
  function kachelnPruefen() {
    if (!kachelMass || kachelUhr || (!kachelNeu && (editor?.schreibweg?.projekt?.() ?? null) === kachelStand)) return;
    const spaeter = globalThis.requestIdleCallback ?? (f => setTimeout(f, 60));
    kachelUhr = spaeter(kachelnZeichnen, {timeout: 400}) || 1;
  }
  if (typeof ResizeObserver === 'function') {
    const kachelWaechter = new ResizeObserver(e => {
      // Links steht die Nummer auf eigenem Grund, das Bild beginnt daneben (`--kachel-nr` in seq-dock.css).
      const b = Math.round(e[0]?.contentRect.width ?? 0) - 16; if (b === kachelMass || b < 8) return;
      kachelMass = b; kachelNeu = true; kachelnPruefen();
    });
    const erste = plaetze?.querySelector('[data-platz]'); if (erste) kachelWaechter.observe(erste);
  }
  if (document.documentElement) new MutationObserver(() => { kachelNeu = true; kachelnPruefen(); })
    .observe(document.documentElement, {attributes: true, attributeFilter: ['data-thema']});
  let geraeteSatz = 'Katalog der Beatgeräte wird geladen';
  /** Wählt die Spur einer Geräterolle (ohne Rolle die erste mit Spur); `false`, wenn es gerade nicht geht. */
  function spurDerRolle(g, rolle, waehle = waehleKanal) {
    const spur = g.rollen?.find(r => r.spur && (!rolle || r.rolle === rolle))?.spur;
    let nr = -1;
    try { nr = seqBesitzer(editor.schreibweg.projekt(), projekt.adresse?.() || 'global').spuren.findIndex(s => s.id === spur); } catch { /* ohne Projekt */ }
    return nr >= 0 && waehle(nr);
  }
  // Dazu, was klingt und wo: Daraus zeigen die Knöpfe im Lauf den Wert einer Fahrt.
  function ebeneBild() {
    const o = editor?.ort?.aktuell();
    // `spielt`: Ob die Zeitlinie läuft, nicht ob ihr Kopf im gezeigten Muster steht. `klingt`/`klingtTick`: welches
    // Muster klingt und wo; daraus zeigen die Knöpfe die Fahrt.
    return o ? {laeuft: o.laeuft, spielt: Boolean(o.transport || o.spielt || o.laeuft), tick: o.tick,
      musterId: o.musterId, klingt: o.klingt ?? null, klingtTick: o.klingtTick ?? null, kette: editor?.kettenLage?.() ?? null}
      : {laeuft: false, spielt: false, tick: 0, musterId: null, klingt: null, klingtTick: null};
  }
  function waehleKanal(nr, wie) {
    if (editor && !editor.darfWechseln()) return false;
    return waehleStimme(nr, wie) !== false;
  }
  /**
   * Eine Spur, im Dock oder an ihrem Gerät gewählt: Ihre Zeile und der offene Reiter stehen im selben Bild. Alles andere zeichnet das
   * nächste; im Klick kostete es noch einmal so viel.
   */
  function waehleGleich(nr) {
    if (!editor?.spurWaehlen) return waehleKanal(nr);
    if (!editor.spurWaehlen(nr)) return false;
    dockFolgt(nr);
    return true;
  }
  navigation.addEventListener('keydown', e => {
    const ids = [...knoepfe.keys()].filter(id => !IM_DOCK.has(id)), i = ids.findIndex(id => knoepfe.get(id) === e.target);
    if (i < 0) return;
    const ziel = {ArrowRight:(i+1)%ids.length, ArrowLeft:(i+ids.length-1)%ids.length, Home:0, End:ids.length-1}[e.key];
    if (ziel === undefined) return;
    e.preventDefault(); e.stopPropagation(); waehleAnsicht(ids[ziel], true);
  });
  // ── Kanalreiter als Pult
  // Die Schieber aus index.js bleiben die Quelle (Hörer, Engine-Adresse, Sperre); sie bekommen eine Drehknopf-Hülle
  // (`drehregler.js`, dieselbe Hand wie Deck und Gerätefront). Gezeichnet wird bei `input` und im Studio-Bild, weil
  // index.js Werte aus der Mischung ohne Ereignis schreibt.
  const svgDa = typeof document.createElementNS === 'function';
  const drehHuellen = [], vertreter = [];
  const SPIELWEISE_SYMBOL = {poly:'poly', mono:'mono', legato:'legato', glide:'gleiten'};
  const FILTER_SYMBOL = {sweep:'kanalfilter', lp:'tiefpass', hp:'hochpass', bp:'bandpass'};
  const BAND = {high:['hoehen','Höhen'], mid:['mitten','Mitten'], low:['baesse','Bässe'], filter:['kanalfilter','Filter']};
  function huelle(regler, groesse, mitte = false) {
    const h = baue('div', `dreh seq-dreh${mitte ? ' dreh-mitte' : ''}`);
    h.style?.setProperty?.('--groesse', `${groesse}px`);
    const zeiger = baue('span', 'zeiger'); zeiger.setAttribute('aria-hidden', 'true');
    regler.before(h); h.append(zeiger, regler);
    ruesteDrehregler(regler);
    regler.addEventListener('input', () => zeichneDrehregler([h]));
    drehHuellen.push(h);
    return h;
  }
  function stellvertreter(host, feld, form, gruppenname) {
    const leiste = baue('span', 'seq-segmente'); leiste.setAttribute('role', 'group'); leiste.setAttribute('aria-label', gruppenname);
    const knoepfe = [];
    for (const o of [...(feld.options ?? [])]) {
      const f = form(o), k = baue('button', 'seq-segment', f.symbol && svgDa ? '' : f.wort); k.type = 'button';
      if (f.symbol && svgDa) { k.append(symbol(f.symbol, 16)); k.dataset.nurSymbol = 'true'; }
      k.setAttribute('aria-label', f.titel); k.title = f.titel; k.dataset.wert = o.value; k.setAttribute('aria-pressed', 'false');
      k.addEventListener('click', () => {
        if (feld.disabled || feld.value === o.value) return;
        feld.value = o.value; feld.dispatchEvent(new Event('change', {bubbles: true})); zeichneVertreter(eintrag);
      });
      knoepfe.push(k); leiste.append(k);
    }
    feld.classList.add('seq-vertreten');
    host.append(leiste);
    const eintrag = {feld, knoepfe, stand: ''};
    vertreter.push(eintrag); zeichneVertreter(eintrag);
  }
  function zeichneVertreter(e) {
    const stand = `${e.feld.value}|${e.feld.disabled}`;
    if (stand === e.stand) return;
    e.stand = stand;
    for (const k of e.knoepfe) { k.setAttribute('aria-pressed', String(k.dataset.wert === e.feld.value)); k.disabled = e.feld.disabled; }
  }
  function abschnittKopf(wort, abschnitt, bild, klasse = '') {
    const k = baue('h4', `seq-reglergruppe ${klasse}`.trim(), svgDa ? '' : wort); k.dataset.abschnitt = abschnitt;
    if (svgDa) k.append(symbol(bild, 16), baue('span', '', wort));
    return k;
  }
  /** Höhen · Mitten · Bässe · Filter in einer Reihe (Pult-Reihenfolge), Kill als `stumm`, Filterart als Segmente, Send 28 px. */
  function ruesteKanalzug(feld) {
    const baender = [...feld.querySelectorAll('.seq-zug-band')].filter(b => b.querySelector('input.seq-zug-regler'));
    if (!baender.length) return;
    const rollen = new Map(baender.map(b => [b, (b.querySelector('input.seq-zug-regler').dataset.rolle ?? '').replace('seq-zug-', '')]));
    const rolle = b => rollen.get(b);
    const reihe = baue('div', 'seq-eq-reihe'); reihe.setAttribute('role', 'group'); reihe.setAttribute('aria-label', 'Höhen, Mitten, Bässe und Filter');
    baender[0].before(reihe);
    for (const r of ['high', 'mid', 'low', 'filter']) {
      const band = baender.find(b => rolle(b) === r); if (!band) continue;
      const regler = band.querySelector('input.seq-zug-regler'), [bild, wort] = BAND[r];
      const zelle = baue('div', 'seq-eq-zelle'); zelle.dataset.band = r;
      const kopf = baue('span', 'seq-eq-symbol', svgDa ? '' : wort); kopf.title = wort; kopf.setAttribute('aria-hidden', 'true');
      if (svgDa) kopf.append(symbol(bild, 16));
      zelle.append(kopf); reihe.append(zelle);
      // Alle vier sind zweiseitig (Mitte = neutral, 500 bzw. 0): Der Bogen läuft aus der Mitte wie am Deck.
      zelle.append(regler); huelle(regler, 36, true);
      const kill = band.querySelector('.seq-zug-kill');
      if (kill) { mitSymbol(kill, 'stumm', '', kill.getAttribute('aria-label') ?? `${wort} abschalten`); kill.title = kill.getAttribute('aria-label') ?? ''; zelle.append(kill); }
      const typ = band.querySelector('select');
      if (typ) {
        const segmente = baue('div', 'seq-filterarten'); reihe.after(segmente);
        segmente.append(typ);
        stellvertreter(segmente, typ, o => ({symbol: FILTER_SYMBOL[o.value] ?? null, wort: o.textContent.trim(), titel: `Filterart ${o.textContent.trim()}`}), 'Filterart');
      }
      band.classList.add('seq-zug-umgehaengt');
    }
    const send = baender.find(b => rolle(b) === 'send');
    if (send) {
      huelle(send.querySelector('input.seq-zug-regler'), 28).classList.add('seq-dreh-send');
    }
  }
  const spurKarten = [];
  const klangwahl = nr => spurKarte(nr)?.spur.querySelector('select.seq-klang') ?? null;
  /** Die Karte einer Spur mit ihren Klangreglern, gebaut beim ersten Gebrauch; `null`, wo es die Spur nicht gibt. */
  function spurKarte(nr) {
    if (spurKarten[nr]) return spurKarten[nr];
    const teile = spurTeile(nr); if (!teile) return null;
    const {name, feld} = teile;
    const spur = baue('div', 'seq-spurkarte');
    const auswahl = baue('button', 'seq-spurwahl', `Spur ${nr + 1}`);
    auswahl.type = 'button'; auswahl.setAttribute('aria-pressed', 'true');
    auswahl.addEventListener('click', () => waehleKanal(nr));
    spur.append(auswahl, name);
    // Die Choke-Gruppe bekommt eine eigene Zeile mit Namen und fünf Knöpfen „– 1 2 3 4“ aus den Optionen des Felds.
    // Das Feld bleibt verborgen die Quelle: Die Knöpfe setzen seinen Wert und lösen `change` aus, wie die Hand es
    // täte; der Satz „gleiche Gruppe schneidet einander ab“ steht im Titel der Gruppe.
    const choke = name.querySelector('.seq-name-fuss > .seq-choke');
    if (choke) {
      const chokeZeile = baue('span', 'seq-choke-zeile');
      choke.before(chokeZeile);
      chokeZeile.append(baue('span', 'seq-choke-wort', 'Choke'), choke);
      stellvertreter(chokeZeile, choke, o => ({wort: o.textContent.trim(), titel: o.value
        ? `Choke-Gruppe ${o.textContent.trim()}: gleiche Gruppe schneidet einander ab` : 'Keine Choke-Gruppe'}), 'Choke-Gruppe');
    }
    // Der Pegel der Spur als kleiner Drehknopf an seinem Platz (28 px).
    const pegelRegler = name.querySelector('.seq-name-fuss input[type="range"]');
    if (pegelRegler) huelle(pegelRegler, 28).classList.add('seq-dreh-pegel');
    // Klangwahl, Sample und Pegel wählen dieselbe Spur wie ihr Kartenkopf.
    // Die vorhandenen Hörer bleiben an den originalen Bedienelementen.
    spur.addEventListener('focusin', () => waehleKanal(nr));
    spur.addEventListener('click', e => {
      if (e.target !== auswahl && !auswahl.disabled) waehleKanal(nr);
    });
    feld.classList.add('seq-klangseite');
    const stimmung=baue('label','seq-zug-spielweise','Sample-Stimmung (Halbtöne)');
    const wert=baue('input','');wert.type='number';wert.min='-24';wert.max='24';wert.step='0.01';wert.value='0';
    wert.setAttribute('aria-label',`Sample-Stimmung von Stimme ${nr+1} in Halbtönen; 0,01 ist ein Cent`);
    wert.addEventListener('change',e=>{
      e.stopPropagation();
      if (!wert.checkValidity()) {wert.value=String(editor.kanalTonhoehe(nr));return;}
      const halbtoene=wert.valueAsNumber;
      wert.dataset.wartet='true';
      void editor.tonhoeheSetzen(nr,halbtoene).catch(()=>{wert.value=String(editor.kanalTonhoehe(nr));})
        .finally(()=>{wert.dataset.wartet='false';});
    });
    stimmung.classList.add('seq-sample-stimmung');
    stimmung.append(wert);feld.append(stimmung);
    const klangfach = feld.querySelector('.seq-klangfach');
    if (klangfach) klangfach.before(abschnittKopf('Klang formen', 'quelle', 'stimmung', 'seq-reglergruppe-klang'));
    const spielweise = feld.querySelector('.seq-zug-spielweise');
    if (spielweise) {
      spielweise.before(abschnittKopf('Kanalzug', 'filter', 'kanalfilter'));
      const wahl = spielweise.querySelector('select');
      if (wahl) stellvertreter(spielweise, wahl, o => ({symbol: SPIELWEISE_SYMBOL[o.value] ?? null, wort: o.textContent.trim(),
        titel: `${o.textContent.trim()}: ${o.title || ''}`.replace(/: $/, '')}), 'Spielweise');
    }
    ruesteKanalzug(feld);
    ohneTitel(spur); ohneTitel(feld); teile.fuelle?.();
    return (spurKarten[nr] = {spur, auswahl, feld, tonhoehe: wert});
  }
  /** Im Studio nennen sich nur wenige Zeichen beim Zeigen; was sonst einen Titel mitbringt, verliert ihn beim Bau. */
  function ohneTitel(wurzel, ausser = null) {
    for (const el of wurzel.querySelectorAll?.('[title]') ?? []) if (!el.dataset.seqSperrhinweis && !(ausser && el.closest(ausser))) el.removeAttribute('title');
  }
  const notenkopf = baue('div', 'seq-notenkopf'), notentitel = baue('h3', 'seq-ansicht-titel', 'Noten');
  notenkopf.append(notentitel);
  const rollfenster = baue('div', 'seq-notenfenster');
  const pianobereich = baue('div', 'seq-pianobereich');
  pianobereich.append(notenkopf, rollfenster);
  const beat = ansichten.get('beat');
  const beatfenster = baue('div', 'seq-beatfenster');
  // Das Rack beginnt direkt unter der Kopfzeile: Füllen, Leeren und das Menü des Musters stehen links in der Zeile des
  // Lineals, Geräte kommen aus dem Reiter „Klänge“. Der Titel ist für Vorleser da.
  const rackbereich=baue('div','seq-rackbereich');
  rackbereich.append(baue('h3','seq-ansicht-titel seq-nur-vorleser','Raster'),beatfenster);
  /** Setzt ein Gerät als Spurgruppe ein und liefert es: ein Rückgängig-Schritt. */
  async function geraetEinsetzen(inhalt, lokal = null) {
    const vorher = new Set(geraeteListe(editor.schreibweg?.projekt?.()).map(g => g.id));
    // `lokal` bringt das Gerät schon mit, samt Noten; sonst legt die Tat es an.
    await (lokal ? editor.spurenEinsetzen(lokal) : editor.geraetTat({tat: 'geraetAnlegen', besitzer: 'global', ...inhalt}));
    const g = geraeteListe(editor.schreibweg?.projekt?.()).find(x => !vorher.has(x.id));
    if (!g) return null;
    const name = editor.projektName?.() ?? '';
    gruppenZuMerken(name, g.id, false);
    const spur = g.rollen?.find(r => r.spur)?.spur;
    // Die neue Spur wird gewählt, sobald die Engine sie kennt (sie meldet ihre Stimmenzahl erst mit dem nächsten Bericht):
    // Dann zeigt der Reiter „Gerät“ sie, und das Rack rollt zu ihr. Ob ihre Zeile schon im Dokument steht, sagt darüber
    // nichts: Das Rack baut nur, was im Bild ist.
    let runden = 0;
    const holen = () => {
      const klappe = beatfenster.querySelector(`.seq-step-gruppe[data-geraet-gruppe="${g.id}"] .seq-gruppe-klappe`);
      if (klappe?.getAttribute('aria-expanded') === 'false') { gruppenZuMerken(name, g.id, true); klappe.click(); }
      if (!spurDerRolle(g) && ++runden < 100) { setTimeout(holen, 30); return; }
      // Mehrere Spuren: die Zeile des Geräts gehört mit ins Bild. Ein Bild später, dann hat das Rack zur Wahl gerollt.
      requestAnimationFrame(() => {
        beatfenster.querySelector(`.seq-step-gruppe[data-geraet-gruppe="${g.id}"]`)?.scrollIntoView({block: 'nearest'});
        beatfenster.querySelector(`.seq-step-zeile[data-spur="${CSS.escape(spur ?? '')}"]`)?.scrollIntoView({block: 'nearest'});
      });
    };
    requestAnimationFrame(holen);
    return g;
  }
  beat.append(rackbereich);
  // Die Sicht beim Verlassen. Ein verborgenes Rollfenster hat die Höhe 0 und
  // verliert seine Rollstellung (siehe `rollMitte`): Nach „← Pult“ und zurück stünde
  // die Piano Roll sonst wieder bei G9 und das Rack in der ersten Zeile (aus dem
  // Code gefolgert, nicht gemessen).
  let rackOben = null, rackLinks = 0, sichtWunsch = false, sichtPruefung = 0, sichtGestellt = '';
  const rollAnsicht = () => pianobereich.querySelector('.seq-freies-raster');
  const rackAnsicht = () => beatfenster.querySelector('.seq-step-viewport');
  function merkeSicht() {
    const roll = rollAnsicht(), rack = rackAnsicht();
    if (roll?.clientHeight) { rollMitte = roll.scrollTop + roll.clientHeight / 2; rollLinks = roll.scrollLeft; }
    if (rack?.clientHeight) { rackOben = rack.scrollTop; rackLinks = rack.scrollLeft; }
  }
  function stelleSichtHer() {
    if (!sichtWunsch) return;
    // Bei denselben Massen wie beim letzten Herstellen nichts tun.
    const masse = sichtMasse();
    if (masse === sichtGestellt) return;
    const roll = rollAnsicht(), rack = rackAnsicht();
    const rollDa = !!roll?.clientHeight, rackDa = !!rack?.clientHeight;
    if (rollDa && rollMitte !== null) { roll.scrollTop = Math.max(0, rollMitte - roll.clientHeight / 2); roll.scrollLeft = rollLinks; }
    if (rackDa && rackOben !== null) { rack.scrollTop = rackOben; rack.scrollLeft = rackLinks; }
    // Unter „Ausgeben“ hat keine der beiden Flächen eine Höhe; dorthin trägt
    // `waehleAnsicht` die Mitte.
    if (rollDa || rackDa || karte.dataset.ansicht === 'ausgeben') { sichtGestellt = masse; sichtPruefen(); }
  }
  // „Stand“ heisst: ein ganzes Bild lang dieselben Masse. Ändern sich die Masse noch, stellt das
  // nächste Bild die Sicht noch einmal her.
  function sichtMasse() {
    const roll = rollAnsicht(), rack = rackAnsicht();
    return [roll?.clientHeight, roll?.clientWidth, roll?.scrollWidth, rack?.clientHeight, rack?.clientWidth].join();
  }
  let sichtRunden = 0;
  function sichtPruefen() {
    const vorher = sichtMasse();
    cancelAnimationFrame(sichtPruefung);
    sichtPruefung = requestAnimationFrame(() => {
      sichtPruefung = 0;
      if (!sichtWunsch) return;
      // Höchstens zehn Bilder: Eine Fläche, die nie zur Ruhe kommt, bekommt keine Dauerschleife.
      if (sichtMasse() === vorher || ++sichtRunden >= 10) { sichtWunsch = false; sichtRunden = 0; }
      else stelleSichtHer();
    });
  }
  // Bekommt eine Fläche ihre Höhe erst später (das Projekt lädt noch, die Tafel
  // kommt über die Panelverwaltung nach), holt ein Beobachter den Wunsch nach —
  // ausserhalb der Zeichenschleife, in der niemand ein Mass liest (index.js, `zeichne`).
  if (typeof ResizeObserver === 'function') {
    const flaechenbeobachter = new ResizeObserver(() => { stelleSichtHer(); });
    flaechenbeobachter.observe(rollfenster); flaechenbeobachter.observe(beatfenster);
  }
  // Die Noten wohnen im Dock; ihre Seite bleibt leer und verborgen, damit Kennung und Beschriftung stimmen.
  const rampe = finde('.seq-rampe-zeile'), angleich = kopf?.querySelector('.seq-angleich');
  // Der frühere Transportknopf darf keine leere FX-Klappe öffnen.
  fxKlappe?.remove();
  // ── Die eine Kopfzeile
  // Links steht der Block der drei Orte, dahinter: Projekt · Start · Ort · Tempo · Muster · Kette · Ansicht · Verlauf ·
  // Export · Pegel. Was man selten braucht (anderes Projekt, Fassungen, Takte, Lautstärke und Ausgabe), liegt hinter dem
  // Ding, zu dem es gehört.
  const projektKnopf = baue('button', 'seq-projektplakette'); projektKnopf.type = 'button';
  const projektWort = baue('span', 'seq-projektplakette-name', 'Projekt');
  projektKnopf.append(projektWort, ...(svgDa ? [symbol('ab', 16)] : []));
  const projektFlaeche = baue('div', 'seq-projektflaeche');
  const projektKlappe = kopfklappe(projektKnopf, projektFlaeche, {klasse: 'seq-projektklappe', name: 'Projekt öffnen und sichern'});
  // Offen steht der Fokus im Suchfeld: tippen, Enter, das Stück ist da.
  const projektSuchen = () => projektFlaeche.querySelector('.seq-pw-feld')?.focus();
  projektKnopf.addEventListener('click', () => { if (!projektFlaeche.hidden) projektSuchen(); });
  projektFlaeche.addEventListener('seqprojektfertig', () => projektKlappe.zu(true));
  // Der erste Start überhaupt und die Taste im Pult zeigen die Startprojekte. Kommt das erste Stück erst danach an, bleibt die Klappe
  // über ihm offen.
  let klappeBleibt = false;
  function startZeigen() {
    zeichneProjekt(); klappeBleibt = !editor?.projektName?.();
    projektKlappe.auf(); editor?.startprojekte?.zeige();
  }
  projektFlaeche.addEventListener('seqstartzeigen', () => { if (studioOffen()) startZeigen(); });
  ladeOeffnen.addEventListener('click', () => { projektKlappe.auf(); projektSuchen(); });
  leiste.append(projektKlappe.huelle);
  if (kopf) leiste.append(kopf);
  // Ein Paar Zurück und Vor für das ganze Studio, mit dem Namen des Schritts: Noten, Regler, Presets, Gerät
  // einsetzen. Rack und Rolle haben keine eigenen Pfeile mehr; Strg+Z und Strg+Y tun dasselbe.
  const verlaufsPaar = baue('div', 'seq-verlaufspaar'); verlaufsPaar.setAttribute('role', 'group');
  verlaufsPaar.setAttribute('aria-label', 'Verlauf des Projekts');
  const zurueckKnopf = baue('button', 'knopf knopf-schmal seq-verlauf-zurueck'), vorKnopf = baue('button', 'knopf knopf-schmal seq-verlauf-vor');
  for (const [k, name, richtung, taste] of [[zurueckKnopf, 'zurueck', 'rueckgaengig', 'Control+Z'], [vorKnopf, 'vor', 'wiederholen', 'Control+Y']]) {
    k.type = 'button'; k.setAttribute('aria-keyshortcuts', taste); mitSymbol(k, name, '', '');
    k.addEventListener('click', () => void editor?.verlaufFahren(richtung));
    verlaufsPaar.append(k);
  }
  leiste.append(navigation, verlaufsPaar);
  let verlaufGezeichnet = '';
  function zeichneVerlauf() {
    const v = editor?.verlaufStand?.() ?? null;
    const zurueck = v && v.rueckgaengig > 0, vor = v && v.wiederholen > 0;
    const noch = v?.offen ?? 0, marke = `${zurueck}|${vor}|${v?.marke}|${v?.markeVor}|${v?.bedienbar}|${noch}`;
    if (marke === verlaufGezeichnet) return;
    verlaufGezeichnet = marke;
    // Drücke, die noch abgearbeitet werden, stehen als Zahl am Pfeil: „noch drei“, dann zwei, dann nichts.
    zurueckKnopf.dataset.noch = noch > 0 ? String(noch) : ''; vorKnopf.dataset.noch = noch < 0 ? String(-noch) : '';
    zurueckKnopf.disabled = !zurueck || !v.bedienbar; vorKnopf.disabled = !vor || !v.bedienbar;
    zurueckKnopf.setAttribute('aria-label', zurueck ? `Zurück: ${v.marke ?? 'letzter Schritt'}` : 'Zurück: nichts zurückzunehmen');
    vorKnopf.setAttribute('aria-label', vor ? `Vor: ${v.markeVor ?? 'nächster Schritt'}` : 'Vor: nichts zu wiederholen');
    seqSperrHinweis(zurueckKnopf, zurueckKnopf.disabled && v?.bedienbar !== false ? 'Keine Änderung zum Zurücknehmen – zuerst Noten oder Geräte bearbeiten.' : '');
    seqSperrHinweis(vorKnopf, vorKnopf.disabled && v?.bedienbar !== false ? 'Keine Änderung zum Wiederholen – zuerst einen Schritt zurücknehmen.' : '');
  }
  // Zwischen Lautstärke und Ausgabe steht der Summenpegel. Das Studio liegt über dem
  // ganzen Pult.
  const pegel = baue('div', 'seq-summenpegel');
  pegel.setAttribute('role', 'meter'); pegel.setAttribute('aria-label', 'Pegel des Studios in Dezibel');
  pegel.setAttribute('aria-valuemin', '-60'); pegel.setAttribute('aria-valuemax', '0');
  const pegelbahn = baue('span', 'seq-summenpegel-bahn'), pegelzahl = baue('output', 'wortstapel seq-summenpegel-zahl');
  const pegeldeckel = baue('span', 'seq-summenpegel-deckel'); pegelbahn.append(pegeldeckel);
  // Töne, die unter Last wegfielen: ein Zeichen vor dem Pegel, nur solange es gerade geschieht. Sein Platz bleibt frei.
  const kuerzung = baue('span', 'seq-gekuerzt'); kuerzung.setAttribute('role', 'img');
  if (typeof document.createElementNS === 'function') kuerzung.append(symbol('warnung', 13));
  pegel.append(kuerzung, pegelbahn, pegelzahl);
  // Hinter dem Lautsprecher: Lautstärke und Ausgabe des Sequenzers. Man stellt sie einmal und liest danach den Pegel.
  const pegelKnopf = baue('button', 'knopf knopf-still seq-pegelknopf', svgDa ? '' : 'Pegel'); pegelKnopf.type = 'button';
  mitSymbol(pegelKnopf, 'audio', '', 'Lautstärke und Ausgabe des Sequenzers');
  const pegelFlaeche = baue('div', 'seq-pegelflaeche');
  const pegelKlappe = kopfklappe(pegelKnopf, pegelFlaeche, {klasse: 'seq-pegelklappe', name: 'Lautstärke und Ausgabe des Sequenzers'});
  // Was klingt, als Datei mitschneiden, ohne ins Pult zu wechseln: derselbe Griff wie oben in der Kopfleiste. Stand, Wort
  // und laufende Zeit schreibt `zeichneAufnahmeknoepfe` (index.js) für alle Aufnahmeknöpfe an einer Stelle.
  if (aufnahme) {
    const mitschnitt = baue('button', 'knopf knopf-still seq-aufnahmeknopf'); mitschnitt.type = 'button'; mitschnitt.id = 'studio-aufnahme';
    mitSymbol(mitschnitt, 'aufnahme', '', 'Aufnehmen, was du hörst'); mitschnitt.setAttribute('aria-pressed', 'false');
    const zeitfeld = baue('span', 'seq-aufnahmezeit'); zeitfeld.id = 'studio-aufnahme-zeit'; mitschnitt.append(zeitfeld);
    mitschnitt.addEventListener('click', aufnahme); leiste.append(mitschnitt);
  }
  // Die Bühne: das laufende Stück als Galaxie über dem ganzen Schirm. Steht der Zeiger auf dem Knopf, lädt sie schon.
  const buehneKnopf = baue('button', 'knopf knopf-still seq-buehnenknopf', svgDa ? '' : 'Galaxie'); buehneKnopf.type = 'button'; buehneKnopf.disabled = true;
  // „Bühne“ heißt in den Geräten schon die Breite; hier steht darum, was der Druck tut.
  mitSymbol(buehneKnopf, 'galaxie', '', 'Dein Stück als Galaxie');
  const buehneLaden = () => import('./buehne.js');
  if (svgDa) imLeerlauf('galaxie', () => void buehneLaden().then(b => b.waermeVor(false)).catch(() => {}), 90);
  buehneKnopf.addEventListener('pointerenter', () => void buehneLaden().then(b => b.waermeVor()).catch(() => {}));
  buehneKnopf.addEventListener('click', () => void buehneLaden().then(b => b.oeffneBuehne(studio, buehneKnopf)).catch(() => editorSatz('Die Galaxie ließ sich nicht laden')));
  leiste.append(pegel, pegelKlappe.huelle, buehneKnopf);
  // Der Deckel folgt in jedem Bild auf fester Ebene, die Zahl viermal je Sekunde als Wortstapel.
  const zeigePegelzahl = wortstapel(pegelzahl, '−∞ dB').zeige;
  const zeigeDeckel = strecker(pegeldeckel), messung = pegelmessung();
  zeigeDeckel(1);
  let pegelStand = '', zahlSeit = -Infinity;
  function zeigePegel(spitze, jetzt = performance.now()) {
    const db = spitze > 0 ? 20 * Math.log10(spitze) : -Infinity;
    const anteil = Math.max(0, Math.min(1, (db + 60) / 60)).toFixed(3), ganz = Math.round(db);
    zeigeDeckel(1 - Number(anteil));
    const ueber = String(db > -1);
    if (pegel.dataset.ueber !== ueber) pegel.dataset.ueber = ueber;
    const text = !(db > -60) ? '−∞ dB' : ganz === 0 ? '0 dB' : `${ganz < 0 ? '−' : '+'}${Math.abs(ganz)} dB`;
    if (pegelStand === text || (db > -60 && jetzt - zahlSeit < 250)) return;
    pegelStand = text; zahlSeit = jetzt;
    pegel.style?.setProperty?.('--pegel', anteil);
    pegel.setAttribute('aria-valuenow', String(Math.max(-60, Math.min(0, ganz))));
    zeigePegelzahl(text);
  }
  let pegelBildNr = 0, pegelWach = 0, pegelZeit = 0, pegelWert = 0, kuerzungBis = 0;
  function pegelTakt() {
    pegelBildNr = 0;
    const jetzt = performance.now(), dt = Math.min(0.12, (jetzt - pegelZeit) / 1000); pegelZeit = jetzt;
    if (!studioOffen()) { pegelWert = 0; zeigePegel(0, jetzt); return; }
    const adresse = projekt.adresse?.() || 'global', s = messung.lies(adresse, jetzt);
    // Ein Deck klingt durch seinen Kanalzug: Dort steht, was die Summe davon hat, wie im Laufband und im Mixer.
    pegelWert = pegelFall(pegelWert, adresse === 'global' ? s.summe : s.master ?? s.summe, dt);
    if (pegelWert < 0.001) pegelWert = 0; else pegelWach = jetzt + 900;
    zeigePegel(pegelWert, jetzt);
    if (kuerzungBis && jetzt >= kuerzungBis) { kuerzungBis = 0; kuerzung.dataset.an = 'false'; }
    if (jetzt < pegelWach || kuerzungBis) pegelBildNr = requestAnimationFrame(pegelTakt);
  }
  messung.beiTon(() => { pegelWach = performance.now() + 900; if (!pegelBildNr && studioOffen()) pegelBildNr = requestAnimationFrame(pegelTakt); });
  messung.beiKuerzung((adresse, spuren) => {
    if (adresse !== (projekt.adresse?.() || 'global')) return;
    let namen = [];
    try { const alle = seqBesitzer(editor.schreibweg.projekt(), adresse).spuren; namen = spuren.map(nr => alle[nr]?.name).filter(Boolean); } catch { /* ohne Projekt */ }
    const wer = namen.length > 3 ? `${namen.slice(0, 3).join(', ')} und ${namen.length - 3} weitere` : namen.join(', ');
    const satz = `Zu viele Töne zugleich, live gekürzt: ${wer || 'eine Spur'}. Im Export klingen alle.`;
    if (kuerzung.title !== satz) { kuerzung.title = satz; kuerzung.setAttribute('aria-label', satz); }
    kuerzungBis = performance.now() + 5000; if (kuerzung.dataset.an !== 'true') kuerzung.dataset.an = 'true';
  });
  if (ausgabe) {
    ausgabe.classList.add('seq-ausgabe');
    if (typeof document.createElementNS === 'function') ausgabe.prepend(symbol('audio', 16));
    pegelFlaeche.append(ausgabe);
  }
  // Bei einem Deck klingt dessen Sequenzer über den Kanalzug des Decks; Lautstärke
  // und Ausgabe gelten nur für den globalen (index.js sperrt sie dann). Statt zweier
  // grauer Regler ohne Wort steht an ihrer Stelle der Satz, der das sagt.
  const lautstaerke = (finde('#seq-gain') ?? kopf?.querySelector('#seq-gain'))?.closest('.regler') ?? null;
  const nurGlobal = baue('span', 'seq-nur-global'); nurGlobal.hidden = true;
  if (lautstaerke) pegelFlaeche.prepend(lautstaerke);
  pegelFlaeche.append(nurGlobal);
  const hoerblock = lautstaerke && hoerpegel && svgDa ? ruesteHoerpegel({regler: lautstaerke, knopf: pegelKnopf, pegel, quelle: hoerpegel}) : null;
  if (fx) {
    const paar = baue('section', 'seq-fxpaar'); paar.setAttribute('aria-label', 'Effektpaar der Stimmen');
    fx.classList.add('seq-fx-tafel'); paar.append(baue('h3', 'seq-klappentitel', 'Effektpaar'), fx); pegelFlaeche.append(paar);
  }
  leiste.append(engineStand);
  // ── Export im Studiokopf
  // Der Knopf trägt den Zustand: `verbindet` beim Rechnen, `haken` 3 s nach Erfolg, `warnung` bei einer Absage. Danach
  // liegt unter ihm eine Überlage wie „Fassungen“ (verschiebt nichts; Escape und ein Klick daneben schließen sie):
  // `haken`, Name · Dauer · Spitze und die Deckplaketten — aufs Deck in zwei Klicks statt fünf; bei einer Absage
  // `warnung` und der Satz.
  const svgOk = () => typeof document.createElementNS === 'function';
  const EXPORT_SATZ = 'Export: den Beat mit den Werten aus „Ausgeben“ in die Bibliothek rechnen';
  const exportPlatz = baue('span', 'seq-export-platz');
  const exportKnopf = baue('button', 'knopf knopf-schmal seq-export-kopf', 'Export'); exportKnopf.type = 'button';
  exportKnopf.id = 'seq-export-kopf'; exportKnopf.setAttribute('aria-expanded', 'false');
  mitSymbol(exportKnopf, 'export', 'In die Bibliothek rechnen', EXPORT_SATZ);
  const exportUeberlage = baue('div', 'seq-export-ueberlage'); exportUeberlage.hidden = true;
  exportUeberlage.setAttribute('role', 'group'); exportUeberlage.setAttribute('aria-label', 'Ergebnis des Exports');
  exportPlatz.append(exportKnopf, exportUeberlage);
  // Er liegt in der Projektklappe: Der eine sichtbare Weg zur Datei ist „Ausgeben“.
  projektFlaeche.append(exportPlatz);
  let exportZustand = '', exportUhr = 0, exportLaeuft = false, exportFrage = null;
  function exportZeigen(art) {
    if (art === exportZustand) return;
    exportZustand = art; exportKnopf.dataset.zustand = art;
    exportKnopf.setAttribute('aria-busy', String(art === 'verbindet'));
    const bild = exportKnopf.querySelector('svg');
    if (bild && svgOk()) bild.replaceWith(symbol(art || 'export', 16));
  }
  function exportZu(zumKnopf = false) {
    if (exportUeberlage.hidden) return;
    exportUeberlage.hidden = true; exportKnopf.setAttribute('aria-expanded', 'false');
    if (exportZustand === 'warnung') exportZeigen('');
    if (zumKnopf) exportKnopf.focus({preventScroll: true});
  }
  document.addEventListener?.('pointerdown', e => { if (!exportUeberlage.hidden && !exportPlatz.contains(e.target)) exportZu(); }, true);
  // Escape gehört einem offenen Dialog (Objektkarte, Varianten), sonst der Überlage; der Fokus anderswo schließt sie.
  document.addEventListener?.('keydown', e => {
    if (e.key !== 'Escape' || exportUeberlage.hidden || document.querySelector('dialog[open]')) return;
    e.preventDefault(); e.stopPropagation(); exportZu(exportPlatz.contains(document.activeElement));
  }, true);
  exportPlatz.addEventListener('focusout', e => { if (!exportUeberlage.hidden && e.relatedTarget && !exportPlatz.contains(e.relatedTarget)) exportZu(); });
  const exportDecks = () => ausgebenSeite?.decks?.() ?? ausgeben?.decks?.() ?? [];
  /** „Name · 1,9 s · −20,3 dBFS“: aus dem Ergebnis oder (Rückweg) aus der Zeile des Reiters. */
  function exportMass(e) {
    const teile = [e.name || 'Beat'];
    if (e.mass) teile.push(e.mass.replace(/^(.*?) · Spitze /, '$1 · '));
    else {
      if (Number.isFinite(e.dauerS)) teile.push(`${e.dauerS.toFixed(1).replace('.', ',')} s`);
      const s = Number(e.spitze);
      if (s > 0.0001) { const db = 20 * Math.log10(s); teile.push(`${db < 0 ? '−' : '+'}${Math.abs(db).toFixed(1).replace('.', ',')} dBFS`); }
    }
    return teile.join(' · ');
  }
  /** Rückweg ohne Vertrag: Dieselbe Rückfrage wie in der Liste — ein spielendes Deck lädt erst beim zweiten Klick. */
  function exportAufsDeck(e, kurz) {
    const laeuft = exportDecks().find(d => d.kurz === kurz)?.laeuft === true;
    const gefragt = exportFrage?.kurz === kurz && exportFrage.pfad === e.pfad && Date.now() - exportFrage.zeit < 5000;
    if (laeuft && !gefragt) { exportFrage = {kurz, pfad: e.pfad, zeit: Date.now()}; return 'rueckfrage'; }
    exportFrage = null;
    if (typeof ausgeben?.ladeInDeck !== 'function') return 'gesperrt';
    ausgeben.ladeInDeck(kurz, e.pfad, e.name || e.pfad);
    return 'geladen';
  }
  function exportPlakette(e, kurz, text) {
    const gross = kurz.toUpperCase(), satz = `Auf Deck ${gross} legen`;
    const k = baue('button', 'deck-plakette seq-export-plakette', gross); k.type = 'button'; k.dataset.deck = kurz;
    k.setAttribute('aria-label', satz); k.title = satz;
    let uhr = 0;
    const zurueck = () => { k.textContent = gross; delete k.dataset.rueckfrage; k.setAttribute('aria-label', satz); k.title = satz; };
    k.addEventListener('click', () => {
      const r = typeof ausgebenSeite?.aufsDeck === 'function' ? ausgebenSeite.aufsDeck(e.pfad, kurz) : exportAufsDeck(e, kurz);
      clearTimeout(uhr);
      if (r === 'rueckfrage') {
        // Die Rückfrage steht an genau der Plakette, die entscheidet (5 s); der zweite Klick lädt.
        const frage = `Deck ${gross} spielt: noch einmal klicken, um es zu ersetzen`;
        k.dataset.rueckfrage = 'true'; if (svgOk()) k.replaceChildren(symbol('warnung', 16));
        k.setAttribute('aria-label', frage); k.title = frage;
        uhr = setTimeout(zurueck, 5000);
        return;
      }
      zurueck();
      for (const p of exportUeberlage.querySelectorAll('.seq-export-plakette')) delete p.dataset.geladen;
      if (r === 'geladen') { k.dataset.geladen = 'true'; text.textContent = `${exportMass(e)} · auf Deck ${gross}`; }
      else text.textContent = `${exportMass(e)} · Deck ${gross} gerade nicht bereit`;
    });
    return k;
  }
  function exportUeberlageAuf(e, satz) {
    const zeile = baue('p', 'seq-export-zeile'), text = baue('span', 'seq-export-text', e ? exportMass(e) : satz);
    if (svgOk()) zeile.append(symbol(e ? 'haken' : 'warnung', 16));
    zeile.append(text);
    const teile = [zeile];
    const decks = e?.pfad ? exportDecks() : [];
    if (decks.length) {
      const reihe = baue('div', 'seq-export-decks'); reihe.setAttribute('role', 'group'); reihe.setAttribute('aria-label', 'Auf ein Deck legen');
      if (svgOk()) { const bild = symbol('decks', 16); bild.classList.add('seq-export-decksbild'); reihe.append(bild); }
      for (const d of decks) reihe.append(exportPlakette(e, d.kurz, text));
      teile.push(reihe);
    }
    exportUeberlage.replaceChildren(...teile);
    exportUeberlage.dataset.art = e ? 'gut' : 'warnung';
    exportUeberlage.hidden = false; exportKnopf.setAttribute('aria-expanded', 'true');
  }
  /** Rückweg ohne Vertrag: der Knopf des Reiters, das Ergebnis aus seiner Standzeile und der obersten Zeile der Liste. */
  function exportUeberReiter() {
    const seite = ansichten.get('ausgeben'), knopf = seite?.querySelector('#seq-ausgabe-rechne');
    const stand = seite?.querySelector('#seq-ausgabe-stand');
    if (!knopf || !stand || knopf.disabled || typeof MutationObserver !== 'function') return Promise.resolve(null);
    return new Promise(fertig => {
      const beob = new MutationObserver(() => {
        const art = stand.dataset.art;
        if (art !== 'gut' && art !== 'schlecht') return;
        beob.disconnect();
        if (art === 'schlecht') { fertig({fehler: stand.textContent.trim()}); return; }
        const zeile = seite.querySelector('#seq-ausgabe-liste li'), k = zeile?.querySelector('[data-pfad]');
        fertig(k ? {pfad: k.dataset.pfad, name: zeile.querySelector('.seq-beat-datei')?.textContent ?? '',
          mass: zeile.querySelector('.seq-beat-mass')?.textContent ?? ''} : null);
      });
      beob.observe(stand, {attributes: true, attributeFilter: ['data-art'], childList: true, characterData: true, subtree: true});
      knopf.click();
      // Begonnen hat der Klick nur, wenn die Standzeile jetzt „rechnet …“ sagt.
      if (!/^rechnet/.test(stand.textContent.trim())) { beob.disconnect(); fertig(null); }
    });
  }
  async function exportieren() {
    if (exportLaeuft || exportKnopf.disabled) return;
    exportLaeuft = true; clearTimeout(exportUhr); exportZu(); exportZeigen('verbindet');
    let e = null, satz = '';
    try {
      e = typeof ausgebenSeite?.rechneJetzt === 'function' ? await ausgebenSeite.rechneJetzt() : await exportUeberReiter();
      if (e?.fehler) { satz = e.fehler; e = null; }
      else if (!e) { const z = ausgebenSeite?.zustand?.(); satz = z?.absage || z?.grund || 'Export nicht begonnen: Ausgeben ist beschäftigt oder kein Projekt offen'; }
    } catch (f) { satz = f?.message ?? String(f); }
    exportLaeuft = false;
    exportZeigen(e ? 'haken' : 'warnung');
    if (e) exportUhr = setTimeout(() => { if (exportZustand === 'haken') exportZeigen(''); }, 3000);
    exportUeberlageAuf(e, satz);
  }
  exportKnopf.addEventListener('click', () => void exportieren());
  /** Gesperrt, solange „Ausgeben“ nicht rechnen kann; der Grund steht im Hinweis. Schreibt nur bei Änderung. */
  function zeichneExport() {
    const z = ausgebenSeite?.zustand?.() ?? null;
    const reiterKnopf = ansichten.get('ausgeben')?.querySelector('#seq-ausgabe-rechne');
    const gesperrt = !exportLaeuft && (z ? !z.bereit : !ausgebenSeite || !!reiterKnopf?.disabled);
    if (exportKnopf.disabled !== gesperrt) exportKnopf.disabled = gesperrt;
    const hinweis = gesperrt ? (z?.grund || 'Export gerade nicht möglich: ein Projekt öffnen, laufende Exporte abwarten')
      : z?.umfang ? `${EXPORT_SATZ} · ${z.umfang}` : EXPORT_SATZ;
    if (exportKnopf.title !== hinweis) {
      exportKnopf.title = hinweis;
      if (gesperrt) exportKnopf.setAttribute('aria-description', hinweis); else exportKnopf.removeAttribute('aria-description');
    }
  }
  // Zugang zur Gestenkarte des Studios: Der Knopf `frage` steht selbst in der Werkleiste, bevor index.js
  // `ruesteTastenhilfeZugaenge()` ruft. Die Karte kommt dynamisch: Fehlt das Modul, bricht nichts.
  let gestenkarte = null;
  const hilfe = async () => {
    try { gestenkarte ??= (await import('./seq-gestenkarte.js')).ruesteGestenkarte(karte); gestenkarte.oeffne(dock?.istAuf() ? dock.aktiv() : null); } catch { /* ohne Karte still */ }
  };
  const hilfeKnopf = baue('button', 'knopf knopf-still seq-hilfe-knopf', '?'); hilfeKnopf.type = 'button'; hilfeKnopf.id = 'studio-tastenhilfe-knopf';
  mitSymbol(hilfeKnopf, 'frage', '', 'Gesten und Tasten des Studios, Kürzel Fragezeichen');
  hilfeKnopf.setAttribute('aria-label', 'Gesten und Tasten des Studios, Kürzel Fragezeichen');
  hilfeKnopf.setAttribute('aria-keyshortcuts', '?'); hilfeKnopf.title = 'Gesten und Tasten (?)';
  hilfeKnopf.addEventListener('click', () => void hilfe());
  // Der Range behält seine vorhandenen Engine-Hörer. Der Zahleneditor
  // schreibt genau durch diesen Weg und zeigt außerhalb der Eingabe Status.
  const bpm=finde('#seq-bpm')??kopf?.querySelector('#seq-bpm');
  const tempoSatz='Wirkt beim Bestätigen (Enter oder Feld verlassen): das Studio plant die Wiedergabe dann neu';
  const tempo=baue('input','seq-tempo-direkt');tempo.id='seq-tempo-direkt';tempo.type='number';
  tempo.min='40';tempo.max='220';tempo.step='0.1';tempo.setAttribute('aria-label','Tempo in BPM');
  if(bpm) {
    // Tempo bleibt ein Regler, der beim Bestätigen wirkt: Die Zeitlinie plant dann neu. Das steht sichtbar am Feld
    // (⏎), im Titel und in der Vorlesung — nicht als stilles „geht nicht live“.
    tempo.title=tempoSatz;tempo.setAttribute('aria-description',tempoSatz);
    const hinweis=baue('span','seq-bpm-einheit seq-tempo-hinweis','⏎');hinweis.title=tempoSatz;hinweis.setAttribute('aria-hidden','true');
    const tempofeld=baue('label','seq-tempofeld');tempofeld.append(tempo,...(angleich?[]:[baue('span','seq-bpm-einheit','BPM')]),hinweis);
    bpm.closest('.regler').classList.add('seq-tempo-alt');bpm.closest('.regler').after(tempofeld);
    // „BPM“ ist der Griff zur Quelle des Tempos: Tempo und Schlag eines Decks übernehmen.
    if(angleich){
      const einheit=baue('button','seq-bpm-einheit seq-bpm-quelle','BPM');einheit.type='button';einheit.title='Tempo und Schlag von einem Deck übernehmen';
      const tempoFlaeche=baue('div','seq-tempoflaeche');tempoFlaeche.append(angleich);
      tempofeld.after(kopfklappe(einheit,tempoFlaeche,{klasse:'seq-tempoklappe',name:'Tempo und Schlag von einem Deck übernehmen'}).huelle);
    }
    tempo.value=String(Number(bpm.value)/10);
    tempo.addEventListener('change',()=>{
      const zurueck=()=>{tempo.value=String(editor?.tempoGezeigt?.()?.bpm??Number(bpm.value)/10);};
      if(!tempo.checkValidity()||!Number.isFinite(tempo.valueAsNumber)||bpm.disabled){zurueck();return;}
      // Gemerkt oder abgesagt: Das Feld zeigt, was jetzt gilt.
      if(editor?.tempoMerken?.(tempo.valueAsNumber)){zurueck();return;}
      bpm.value=String(Math.round(tempo.valueAsNumber*10));bpm.dispatchEvent(new Event('input',{bubbles:true}));
    });
  }
  if (plaetze) musterleiste.prepend(plaetze);
  if (kopf) kopf.after(ortKurz, ortZeile, musterleiste, laufband); else leiste.append(ortKurz, ortZeile, musterleiste, laufband);
  // Das Deck-Feld und „Deck als Sequenzer nutzen“ gehören zur Frage „woran arbeite ich“, also zum Projekt.
  const deckfeld = kopf?.querySelector('#seq-editor-deck')?.closest('label'), aktivieren = kopf?.querySelector('#seq-editor-aktivieren');
  for (const teil of [deckfeld, aktivieren]) if (teil) projektFlaeche.append(teil);
  mitte.append(ladebereich, inhalt); arbeitsraum.append(mitte);
  // ── Das Dock
  const zugSchalter = baue('button', 'seq-symbolknopf seq-zugschalter'); zugSchalter.type = 'button'; zugSchalter.hidden = true;
  mitSymbol(zugSchalter, 'eq', '', 'Kanalzug der Spur: Klangregelung, Spielweise, Choke');
  zugSchalter.title = zugSchalter.getAttribute('aria-label');
  dockReiterAnmelden(geraetReiter({kanal: kanalHost, kanalkopf: dockKanalkopf, schalter:zugSchalter,
    einfach: (platz, s, beiArt) => ruesteEinfachFront(platz, s, {klangwahl, sampleWahl, einwurf: () => spurEinwurf, beiArt})}));
  dockReiterAnmelden(klaengeReiter({
    klangwahl,
    darf: (still = false) => editor.zustand().bereit && editor.darfWechseln({still}), hoechstens: SEQ_MAX_STIMMEN, stimmenzahl, geraeteSatz: () => geraeteSatz,
    // Derselbe Knopf wie eh und je (index.js gibt der Engine eine Stimme mehr); der Klang folgt, sobald sie da ist.
    neueSpur: wert => {
      const dazu = stimmenzahl?.querySelector('#seq-stimme-dazu');
      if (!dazu || dazu.disabled || stimmenzahl.inert) return false;
      dazu.click();
      if (stimmenWunsch) stimmenWunsch.klang = wert;
      return !!stimmenWunsch;
    },
    // Nach „Neue Spur“ mit der Tastatur geht sie im Raster weiter.
    insRaster: () => beatfenster.querySelector('.seq-step-viewport')?.focus({preventScroll: true}),
    geraetAnlegen: async (e, name = null) => {
      const g = await geraetEinsetzen({art: e.art, ...(name ? {name} : {}), ...(e.quelle === 'werk' ? {preset: e.kennung} : e.quelle === 'vorlage' ? {vorlage: e.kennung} : {})});
      if (g && e.quelle === 'eigen') await editor.geraetTat({tat: 'geraetPreset', geraet: g.id, quelle: 'eigen', kennung: e.kennung});
    },
    // Eine einfache Spur wird gewählt, sobald die Engine sie zählt, wie nach dem Knopf „+“.
    spurMitPhrase: async (e, lokal) => {
      if (e.quelle !== 'einfach') { await geraetEinsetzen(null, lokal); return; }
      stimmenWunsch = {vorher: letzteAnzahl, richtung: 1, steht: true};
      try { await editor.spurenEinsetzen(lokal); } catch (fehler) { stimmenWunsch = null; throw fehler; }
    },
  }));
  dockReiterAnmelden({id: 'noten', name: 'Noten', symbol: 'noten', reihe: 20, sofort: true, bauen: ziel => { ziel.append(pianobereich); }});
  const statusHoerer = new Set(), bildHoerer = new Set([kachelKopf]);
  let letzterStatus = null;
  const hoeren = (satz, h) => { satz.add(h); return () => satz.delete(h); };
  /** Was jeder Dock-Reiter bekommt; beschrieben im Kopf von `seq-dock.js`. */
  const studio = {
    karte, klaviatur: klaviaturHaken,
    get editor() { return editor; }, get schreibweg() { return editor?.schreibweg; }, get ort() { return editor?.ort; },
    katalog: () => katalog, ebene: () => ebene,
    adresse: () => projekt.adresse?.() || 'global', projektName: () => editor?.projektName?.() ?? null,
    sende: w => sende(w), holen: (adresse, o) => holen(adresse, o),
    stimme: () => projekt.stimme?.() ?? 0, stimmen: () => letzteAnzahl,
    waehleStimme: nr => waehleGleich(nr), waehle: nr => waehleGleich(nr),
    fenster: (g, knopf) => fensterOeffnen(g, knopf),
    /** Die Effektkette einer Spur (ab 0) zeigen; aus dem Mixer in voller Höhe geht das Dock auf seine normale Höhe zurück. */
    effekte: nr => { if (!waehleKanal(nr)) return; if (dock.stufe() === 'ganz') dock.setzeStufe('klein', {merken: false}); dock.waehle('effekte'); },
    effektTat: (nr, inhalt, option) => editor.effektTat(null, inhalt, option),
    klangGeaendert: () => editor?.klangGeaendert?.(), klangOffen: () => editor?.klangOffen?.() ?? true, klangAufProbe: nummern => editor?.klangAufProbe?.(nummern),
    effektLive: (nr, id, feld, wert) => editor?.effektLiveBefehl?.(nr, id, feld, wert) ?? null,
    effektSenden: b => editor?.effektLiveSenden?.(b) ?? false,
    name: nr => spurName(nr), geraetDerSpur: nr => geraetDerSpur(nr),
    waehleReiter: id => dock.waehle(id), hoehe: stufe => dock.setzeStufe(stufe),
    status: () => letzterStatus, beiStatus: h => hoeren(statusHoerer, h), beiBild: h => hoeren(bildHoerer, h),
  };
  // Bei einem bloßen Reiterwechsel hat das Raster dieselben Maße.
  const nurReiter = (grund, id) => grund === 'reiter' && id !== 'noten' && dock?.stufe() !== 'ganz';
  dock = ruesteDock({karte, wirt: mitte, studio, darf: () => !editor || editor.darfWechseln(),
    vorWechsel: (grund, id) => { if (!nurReiter(grund, id)) merkeSicht(); }, nachWechsel: (grund) => {
    // Wer das Dock aus der vollen Höhe zieht oder den Reiter wechselt, verlässt „Noten“ oder „Mixer in voller Höhe“.
    if (!ansichtWechselt && dock && ['beat', ...IM_DOCK].includes(karte.dataset.ansicht)) {
      const jetzt = dock.stufe() === 'ganz' && IM_DOCK.has(dock.aktiv()) ? dock.aktiv() : 'beat';
      if (jetzt !== karte.dataset.ansicht) ansichtMelden(jetzt);
    }
    if (dock && nurReiter(grund, dock.aktiv())) return;
    sichtWunsch = true; sichtRunden = 0; sichtGestellt = ''; stelleSichtHer();
  }});
  dock.flaeche.addEventListener('click', klangfamilieMerken);
  // Der Griff „Aufbau“ der Taktwahl: Der Reiter „Ideen“ geht auf und arbeitet in genau diesen Takten (240 Ticks je Schritt).
  karte.addEventListener('seq-aufbau', e => {
    const muster = editor?.ort?.aktuell()?.musterId;
    if (muster && dock.waehle('ideen') !== false) aufbauOeffnen({von: 240 * e.detail.von, bis: 240 * e.detail.bis, muster});
  });
  // Aus Gesang sind Noten geworden: Ihre Spur ist gewählt, und die Rolle im Dock zeigt sie.
  karte.addEventListener('seq-notenrolle', e => { if (e.detail?.seqDeck === (projekt.adresse?.() || 'global') && waehleKanal(e.detail.stimme)) { dock.waehle('noten'); editor?.zeileZeigen?.(e.detail.satz, e.detail.warnt); } });
  if (klaviatur) mitte.append(klaviatur);
  // Rechts in der Naht: was beide Hälften betrifft. Die Klaviatur zeigt sich nur auf Wunsch und kostet zu keine Zeile.
  const tastenKnopf = baue('button', 'seq-symbolknopf seq-klaviaturschalter'); tastenKnopf.type = 'button';
  mitSymbol(tastenKnopf, 'tastatur', '', 'Klaviatur und Aufnahme');
  tastenKnopf.setAttribute('aria-controls', 'seq-klaviatur-huelle');
  const tastenStand = () => { const auf = !!klaviatur?.open; tastenKnopf.setAttribute('aria-expanded', String(auf)); tastenKnopf.setAttribute('aria-pressed', String(auf)); };
  tastenKnopf.addEventListener('click', () => { if (klaviatur) { klaviatur.open = !klaviatur.open; tastenStand(); } });
  klaviatur?.addEventListener('toggle', tastenStand); tastenStand();
  dockKanalkopf.append(spurKontext);
  // „Behalten“ steht zwischen dem Schalter, der kommt und geht, und den festen Zeichen: So bleibt sein Platz immer gleich.
  const behaltenPlatz = baue('span', 'seq-behalten-platz'), rueckschauPlatz = baue('span', 'rb-platz');
  dock.rechts.append(rueckschauPlatz, zugSchalter, behaltenPlatz, mitlaufenWahl, ...(klaviatur ? [tastenKnopf] : []), hilfeKnopf);
  // Das Spurenband wohnt im Reiter „Klänge“. Bis der sich baut, wartet es in dessen Fläche: Die Sperren des Editors suchen es in der Karte.
  if (stimmenzahl) dock.flaeche.querySelector('#seq-dock-klaenge')?.append(stimmenzahl);
  // Was hier noch in der Karte steht, ist die geleerte Hülle ihrer Teile.
  karte.replaceChildren(leiste, arbeitsraum); karte.classList.add('seq-arbeitsplatz');
  let quellziel=null,quellfehler=null;
  try {quellziel=seqQuellzielAusUrl(globalThis.location?.href??'http://localhost/');}
  catch(e){quellfehler=`Notenquelle nicht geöffnet: ${e.message}`;}
  editor = ruesteSeqProjektEditor({karte,host:rollfenster,schrittrasterHost:beatfenster,abschnittHost:ansichten.get('arrangement'),musterleiste,
    quellziel,quellfehler,klangSuchen:()=>{ if (dock.waehle('klaenge')) klangSuche(karte); },
    geraetZeigen:()=>{ if (dock.stufe()==='ganz') dock.setzeStufe('klein',{merken:false}); dock.waehle('geraet'); },
    fahrtZeigen:id=>fahrtRegler.zeige(id,()=>dock.waehle('fahrten')),
    ...projekt,waehleStimme:waehleKanal,oeffnePianoRoll:nr=>{waehleKanal(nr);waehleAnsicht('noten');},laufAnzeige:zeigeLauf,
    mitlaufen:()=>mitlaufenFeld.checked,geraeteRack,wechselTakte:()=>wechselwahl.takte(),dockFolgen:()=>dockFolgt(projekt.stimme()),
    // Der Weg zur nächsten Spur steht im Raster unter der letzten; nach einer Kopie ist das Menü des Musters zu.
    drop:dropAn('studio'),neueSpur:{arten:NEUE_SPUR.map(familie).map(f=>({id:f.id,name:f.name,zeichen:f.symbol,farbe:f.farbe})),tat:klaengeOeffnen},nachKopie:()=>musterKlappe.zu()});
  // Die Meldezeile steht über der Naht: in jeder Ansicht und bei jeder Dockhöhe dieselbe Stelle, kein Regler darunter.
  const meldezeile=karte.querySelector?.('.seq-meldeband-anker');
  if (meldezeile) dock.naht.before?.(meldezeile);
  // Darunter, fest an der Naht, die acht Kacheln: Eine Meldung schiebt sie nicht unter der Hand weg.
  if (svgDa && typeof ResizeObserver === 'function') {
    const besetzung = ruesteBesetzung({studio});
    dock.naht.before(besetzung.leiste); dock.rechts.prepend(besetzung.schalter);
  }
  // Dateien aus dem Explorer, auf jede Zeile und unter die letzte.
  const spurEinwurf = svgDa && sampleAuf ? ruesteSpurEinwurf({raster: beatfenster, studio, sampleAuf, voll: () => letzteAnzahl >= SEQ_MAX_STIMMEN,
    still: () => !ebeneBild().spielt && !ausgeben?.decks?.().some(d => d.laeuft),
    neueSpur: () => new Promise((da, nein) => {
      const dazu = stimmenzahl?.querySelector('#seq-stimme-dazu');
      if (!dazu || dazu.disabled || stimmenzahl.inert) { nein(Error('Gerade kommt keine Spur dazu')); return; }
      dazu.click(); stimmenWunsch.da = da;
    })}) : null;
  // „Behalten“ und Fahrtschleife: hört jeden Reglerbefehl mit und schreibt über denselben Schreibweg.
  const fahrten=ruesteFahrtAufnahme({karte,platz:behaltenPlatz,editor,sende:w=>projekt.senden?.(w),katalog:()=>geraeteRack.katalog?.()??null});
  const rueckschau=ruesteRueckschau({karte,platz:rueckschauPlatz,studio});
  // Rechtsklick an jedem Regler: eine Zahl, die Vorgabe, seine Fahrt, seine Bewegung im Takt. Die Bahn öffnet sich im Dock.
  ruesteReglerMenue({fahrt: {...fahrtRegler, oeffne: (ziel, o) => studio.waehleReiter('fahrten') && fahrtRegler.oeffne(ziel, o)}, bewegen: fahrten.bewegen, weiter: ansStudio});
  // Klang je Muster: Der Rack-Pegel einer Gerätespur zeigt den Pegel des klingenden Musters (im Stand den des
  // bearbeiteten), wenn es für die Spur einen eigenen Klang trägt; sonst null, dann gilt der Grundklang aus der
  // Mischung. Nur am globalen Sequenzer.
  let musterPegelStand = {roh: undefined, muster: undefined, je: new Map()};
  pegelMuster?.((nr) => {
    const deck = projekt?.adresse?.();
    if (typeof deck === 'string' && /^[a-p]$/.test(deck)) return null;
    const roh = editor?.schreibweg?.projekt?.();
    const o = editor?.ort?.aktuell?.();
    const muster = o?.spielt ? o?.klingt : o?.musterId;
    if (musterPegelStand.roh !== roh || musterPegelStand.muster !== muster) {
      const klang = traegtMusterKlang(roh) ? eigenerKlang(roh, muster) : null;
      const je = new Map();
      for (const satz of Object.values(klang?.geraete ?? {})) {
        for (const [spur, s] of Object.entries(satz?.spuren ?? {})) if (Number.isFinite(s?.pegelDb)) je.set(spur, s.pegelDb);
      }
      musterPegelStand = {roh, muster, je};
    }
    const spur = roh?.globalSequencer?.trackIds?.[nr];
    return spur ? musterPegelStand.je.get(spur) ?? null : null;
  });
  // Die Position hört auf den Ort des Editors; geschrieben wird nur bei neuem Schritt (erstelleOrt). Im Lauf rund
  // zehnmal je Sekunde: Der vorhandene Textknoten bekommt den neuen Text, statt ersetzt zu werden.
  const schreibeText = (el, text) => {
    if (el.textContent === text) return;
    const k = el.firstChild;
    if (k && k.nodeType === 3 && !k.nextSibling) k.data = text; else el.textContent = text;
  };
  editor.ort?.abonniere(o => {
    const satz = ortText(o), teile = satz.split(' · ');
    // Ohne Muster fehlt der erste Teil; gezählt wird darum von hinten: … · Takt · Schritt · Tick.
    const zahl = t => (/\d+/.exec(t ?? '') ?? ['1'])[0];
    schreibeText(ortZeile, satz);
    schreibeText(ortTakt, zahl(teile.at(-3)));
    ortSchritt.zeige(String(Math.ceil(zahl(teile.at(-2)) / 4)));
  });
  dock.los();
  // Rechts in der Kachelleiste liegt der Drop, immer eine Handbreit neben dem Beat.
  karte.querySelector?.('.sb-drop')?.append(dropFlaeche('studio').wurzel);
  geraeteNachholen();
  // Der Reiter „Ausgeben“ rechnet das gesicherte Projekt über den Editor
  // (der kennt Namen und Sicherungsstand) und legt über das Pult aufs Deck.
  // Ohne `ausgeben` (Modellproben) bleibt die Seite leer.
  const ausgebenSeite=ausgeben
    ? ruesteSeqAusgeben(ansichten.get('ausgeben'),{rendern:(name,durchlaeufe,ziel,ersatz,stems,familie,nahtlos)=>editor.rendern(name,durchlaeufe,ziel,ersatz,stems,familie,nahtlos),planen:(durchlaeufe,stems)=>editor.planen(durchlaeufe,stems),stemSpuren:()=>editor.stemSpuren(),
      projektKontext:()=>editor.objektKontext?.()??null,
      abbrechen:(exportId)=>editor.renderAbbrechen(exportId),eigeneSitzung:()=>projekt.sitzung?.()??null,
      // Nur lesen, ohne Kopie: die Sperre „Muster leer“ je Bild und je Statusbericht.
      projektLesen:editor.objektKontextLesen?()=>editor.objektKontextLesen():null,...ausgeben}) : null;
  const objektAktionen=ausgeben?ruesteSeqObjektaktionen(karte,{editor,decks:ausgeben.decks,token:projekt.token,sitzung:projekt.sitzung,
    exportFertig:e=>ausgebenSeite.ergebnis(e)}):null;
  if(objektAktionen){
    // Diese beiden Quittungen bestellte das Pult bisher nicht. Sie gehören weiterhin derselben Leitung und
    // derselben Editor-Auftragsnummer.
    beobachteEreignisse(e=>{if(e.type==='schnittFortschritt')return true;if(!['dateivorschauBereit','schnittFertig'].includes(e.type))return false;editor.ereignis(e);return true;});
    // Je Objekt ein Einstieg: sein Bild, sein Kurzwort und `mehr` dahinter, überall dieselbe Bauart. Wo das Wort
    // aus Platzmangel ausgeblendet wird (unter 1500 px), bleibt der Satz Name und Hinweis (aria-label).
    const objektKnopf=(host,art,wort,zeichen,satz)=>{
      const k=baue('button','knopf knopf-schmal seq-objektknopf',wort);k.type='button';k.dataset.objekt=art;
      k.setAttribute('aria-haspopup','dialog');k.setAttribute('aria-controls','seq-objektaktionen');
      k.setAttribute('aria-label',satz);
      if(svgDa){k.replaceChildren(symbol(zeichen,16),baue('span','',wort),symbol('mehr',16));k.classList.add('seq-symbolknopf');}
      k.addEventListener('click',()=>objektAktionen.oeffnen(art,k));host.append(k);
    };
    objektKnopf(dockKanalkopf,'stimme','Kanal','fader','Kanal: Aktionen für die gewählte Spur');
    objektKnopf(beatfenster.querySelector('.seq-step-ecke') ?? beatfenster,'muster','Muster','decks','Muster: vorhören, aufs Deck, in den Schnitt, als Datei');
    objektKnopf(notenkopf,'auswahl','Noten','noten','Noten: Aktionen für die gewählten Noten');
    objektKnopf(notenkopf,'bereich','Bereich','region','Bereich: Aktionen für den gewählten Bereich');
  }
  /** Dieselbe Taste noch einmal am Arbeitsplatz: vom Rand der Seite und aus dem Menü am Regler, das nicht in ihm steht. Nahm er sie? */
  function ansStudio(e) {
    const kopie=new KeyboardEvent('keydown',{key:e.key,code:e.code,ctrlKey:e.ctrlKey,shiftKey:e.shiftKey,
      altKey:e.altKey,metaKey:e.metaKey,repeat:e.repeat,bubbles:true,cancelable:true});
    karte.dispatchEvent(kopie);
    return kopie.defaultPrevented;
  }
  // Die Tastatur gehört dem offenen Studio auch dann, wenn nichts den Fokus hat. Während eines Auftrags stehen
  // Rack und Piano Roll auf `inert`, und der Browser nimmt einem inert gewordenen Element den Fokus: Er fällt
  // auf <body>.
  document.addEventListener?.('keydown',e=>{
    if(e.key!=='?'||e.ctrlKey||e.altKey||e.metaKey||e.defaultPrevented||!studioOffen())return;
    if(tipptHier(e.target)||document.querySelector('dialog[open]'))return;
    e.preventDefault(); void hilfe();
  },true);
  document.addEventListener?.('keydown',e=>{
    // Ein Klick auf eine Fläche, die selbst keinen Fokus nimmt, gibt ihn der Tafel um den Arbeitsplatz herum: dasselbe.
    if((e.target!==document.body&&e.target!==tafel)||!e.isTrusted)return;
    // Liegt ein modaler Dialog darüber (Varianten, Objektaktionen), ist der Fokus nur
    // nach einem gesperrten Knopf auf <body> gefallen: Die Leertaste gehört dann nicht
    // dem Transport darunter.
    if(document.querySelector('dialog[open]'))return;
    if(!tafel.classList.contains('seq-studio-offen')||!tafel.getClientRects().length)return;
    // Nur was der Arbeitsplatz angenommen hat, endet hier; alles andere
    // (Tabulator, Einstellungen, Neuladen) geht seinen gewohnten Weg.
    if(ansStudio(e)){e.preventDefault();e.stopImmediatePropagation();}
  },true);
  // Kopf in zwei Zeilen statt drei: Bei 1366 × 768 fraßen Kopf-, Projekt-, Muster-
  // und Reiterzeile 205 von 768 px.
  const projektband=karte.querySelector('.seq-projektband');
  let standEl=null, standSymbol=null, standGezeichnet='';
  /** Der Projektstand als Zeichen, nur bei geändertem Stand oder Satz. */
  function zeichneStand() {
    if(!standEl||!standSymbol)return;
    const status=karte.dataset.seqStatus??'idle', text=standEl.textContent.trim();
    // Auch „Wird gespeichert …“ und jeder andere Wartesatz („… sichert …“, „… wird geladen …“) nur ein Zeichen
    // in seinem festen Platz. Solange etwas sichert oder wartet: `verbindet`.
    const wartesatz=/^Wird gespeichert|(sichert|wird (geladen|vorbereitet|verbunden)) …$/.test(text);
    const standsatz=wartesatz||/(^|· )gesichert$/.test(text);
    const art=['error','conflict'].includes(status)?'warnung'
      :status==='saving'||status==='activating'||(status==='draft'&&standsatz)?'verbindet'
      :status==='idle'&&standsatz?'haken':'';
    // Bei Fehler und Konflikt steht am festen Platz nur das Zeichen mit einem Wort, einzeilig in fester Breite: Der
    // Satz steht im Meldeband im Studiofuß.
    const band=karte.querySelector('.seq-meldeband');
    const wort=art==='warnung'?((band&&!band.hidden&&band.dataset.wort)||(status==='conflict'?'Konflikt':'Fehler')):'';
    const marke=`${art}|${text}|${wort}`;
    if(marke===standGezeichnet)return;
    standGezeichnet=marke;
    const nurZeichen=art==='haken'||art==='verbindet'||art==='warnung';
    standEl.dataset.nurZeichen=String(nurZeichen);
    standSymbol.hidden=!art; standSymbol.dataset.art=art;
    if(art&&typeof document.createElementNS==='function')standSymbol.replaceChildren(symbol(art,16),...(wort?[baue('span','seq-projektstand-wort',wort)]:[]));
    // Ohne Wort nennt das Zeichen sich beim Zeigen; der Satz selbst bleibt als Status im Dokument (Vorleser).
    // Die Warnung ist ein Griff: Klick oder Eingabe stellt den Fokus ins Meldeband (auf seine erste Tat).
    const griff=art==='warnung';
    if(nurZeichen){ standSymbol.title=text; standSymbol.setAttribute('aria-label',wort?`${wort}: ${text}`:text); standSymbol.setAttribute('role',griff?'button':'img'); }
    else { standSymbol.removeAttribute('title'); standSymbol.removeAttribute('aria-label'); standSymbol.setAttribute('aria-hidden','true'); standSymbol.removeAttribute('role'); }
    if(nurZeichen)standSymbol.removeAttribute('aria-hidden');
    // Ein langer Satz endet in „…“; ganz steht er beim Zeigen da.
    if(nurZeichen||!text)standEl.removeAttribute('title'); else standEl.title=text;
    standSymbol.tabIndex=griff?0:-1;
  }
  /** Der feste Platz führt zum Meldeband: die erste sichtbare Tat, sonst das Band selbst. */
  function zumMeldeband(){
    if(standSymbol?.dataset.art!=='warnung')return;
    const band=karte.querySelector('.seq-meldeband');
    if(!band||band.hidden)return;
    const tat=[...band.querySelectorAll('button')].find(k=>!k.hidden&&!k.disabled);
    (tat??band).focus();
  }
  if(projektband){
    projektFlaeche.prepend(projektband);
    const stand=projektband.querySelector('.seq-projektstand');
    if(stand)dock.rechts.prepend(stand);
    // „gesichert“ als Zeichen: ein Haken, wenn gesichert ist, „verbindet“ während des Sicherns, die Warnung mit dem
    // ganzen Satz bei Fehler und Konflikt. Jeder andere Satz (Editorsatz, Ladefehler) bleibt lesbar.
    if(stand){ standEl=stand; standSymbol=baue('span','seq-projektstand-symbol'); standSymbol.hidden=true; projektKlappe.huelle.after(standSymbol);
      standSymbol.addEventListener('click',zumMeldeband);
      standSymbol.addEventListener('keydown',e=>{ if(e.key==='Enter'||e.key===' '){ e.preventDefault(); zumMeldeband(); } }); }
    // Ein neuer Satz wird sofort Zeichen, nicht erst im nächsten vollen Bild: Gemessen
    if(stand&&typeof MutationObserver==='function')new MutationObserver(zeichneStand).observe(stand,{childList:true,characterData:true,subtree:true});
    // Der Griff zum Raster-Beat steht neben dem Satz, der ihn meldet.
    const rasterStopp=projektband.querySelector('.seq-raster-stopp');
    if(stand&&rasterStopp)stand.after(rasterStopp);
    const [oeffnen,neu,erneut]=projektband.querySelectorAll(':scope > button');
    // Unter 1700 px stehen hier nur die Zeichen; der Name bleibt aria-label und Hinweis beim Zeigen.
    mitSymbol(oeffnen,'ordner','Öffnen','Öffnen: das gewählte Projekt laden');
    mitSymbol(neu,'plus','Leer neu','Leer neu: ein neues, leeres Projekt anlegen');
    mitSymbol(erneut,'neu','','Projekt neu von der Platte laden, Entwurf verwerfen');
    // Vier Wege zu einem neuen Stück, zwei je Zeile: leer, mit Kick und Bass, mit dem Klang von hier, als Kopie.
    const kickBass=projektband.querySelector('.seq-neu-kickbass'),neuKlang=projektband.querySelector('.seq-neu-klang'),projektkopie=projektband.querySelector('.seq-projektkopie');
    mitSymbol(kickBass,'familietrommeln','Kick und Bass');
    mitSymbol(neuKlang,'grundklang','Neu mit Klang');
    mitSymbol(projektkopie,'kopie','Kopie');
    // Kopie, Version und Varianten stehen offen in der Projektklappe; die eigene Klappe „Fassungen“ darin entfällt. Ein
    // Griff, der das Projekt wechselt, schließt die Fläche, sobald das neue steht (`zeichne`).
    const kontextHinweis=projektband.querySelector('.seq-kontexthinweis');
    if(kontextHinweis&&stand){
      if(typeof document.createElementNS==='function')kontextHinweis.prepend(symbol('warnung',16));
      stand.before(kontextHinweis);
    }
    const [kopieren,leeren,doppeln]=musterleiste.querySelectorAll('.seq-musteraktionen button');
    mitSymbol(kopieren,'kopie','','Dieses Muster auf den gewählten freien Platz kopieren');
    mitSymbol(leeren,'weg','Leeren',leeren?.getAttribute('aria-label')??'Alle Noten des gewählten Musters entfernen');
    mitSymbol(doppeln,'doppeln','×2','Muster wiederholen: Noten, Fahrten und Länge verdoppeln');
  }
  // Takte, Kopie, ×2, Leeren und die Muster-Werkzeuge gelten dem bearbeiteten Muster: Sie liegen hinter dem einen
  // Zeichen am Ende der acht Kacheln. Die Fläche bleibt Teil der Musterleiste (ihre Hörer sitzen dort).
  const musterMehr = baue('button', 'seq-symbolknopf seq-muster-mehr'); musterMehr.type = 'button';
  mitSymbol(musterMehr, 'mehr', '', 'Muster: Länge, Kopie, verdoppeln, leeren, Werkzeuge');
  const musterFlaeche = baue('div', 'seq-musterflaeche');
  musterFlaeche.append(...[...musterleiste.children].filter(k => k !== plaetze && !k.classList?.contains('seq-sperre')
    && !k.classList?.contains('seq-musteraufnahme') && !k.classList?.contains('seq-meldeband-anker')));
  if (rampe) musterFlaeche.append(rampe);
  // Eine Platte, Zeile für Zeile offen. Sie liegt hier flach; der Umfang der Kopie steht bei der Kopie, das
  // Einfrieren trägt sein Zeichen.
  const werk = musterFlaeche.querySelector?.('.seq-musterwerkzeuge-klappe');
  if (werk) {
    werk.dataset.flach = 'ja'; werk.open = true;
    const kettenfeld = werk.querySelector('.seq-kettenfeld'), varianten = werk.querySelector('.seq-variantenwerkzeuge');
    if (kettenfeld) kettenfeld.open = true;
    if (varianten) varianten.open = true;
    const umfang = werk.querySelector('.seq-werkzeugreihe > label'), taten = musterFlaeche.querySelector('.seq-musteraktionen');
    if (umfang && taten) { umfang.classList.add('seq-kopie-umfang'); taten.append(umfang); }
    for (const [nr, bild, wort] of [[0, 'frost', 'Spur'], [1, 'frost', 'Muster'], [2, 'sonne', 'Auftauen']]) {
      const k = werk.querySelector(`[data-seq-freeze="${nr}"]`);
      mitSymbol(k, bild, wort, k?.getAttribute('aria-label') ?? '');
    }
    // Die Wahl der Bewertung gilt sofort; der zweite Knopf dafür bleibt verborgen.
    const wertung = werk.querySelector('.seq-musterwertung'), werten = werk.querySelector('.seq-musterwerten');
    if (wertung && werten) { werten.hidden = true; wertung.addEventListener('change', () => werten.click()); }
  }
  const musterKlappe = kopfklappe(musterMehr, musterFlaeche, {klasse: 'seq-musterklappe', name: 'Das bearbeitete Muster'});
  // Hinter den Kacheln: wann ein gedrücktes Muster einsetzt.
  if (plaetze) plaetze.after(wechselwahl.knopf, musterKlappe.huelle); else musterleiste.prepend(wechselwahl.knopf, musterKlappe.huelle);
  // Die Studioaufnahme steht in der Klappe der Klaviatur über den Tasten; läuft eine Aufnahme oder wartet ein
  // Entwurf, sagt es der Griff der Klappe auch zugeklappt (seq-arbeitsplatz.css).
  const studioAufnahme=[...musterleiste.children].find(k=>k.classList?.contains('seq-musteraufnahme'));
  if(klaviatur&&studioAufnahme){
    studioAufnahme.classList.add('seq-studioaufnahme');
    klaviatur.querySelector('.seq-klaviatur').before(studioAufnahme);
  }
  mitSymbol(stimmenzahl?.querySelector('#seq-stimme-weg'),'weg','Spur','Letzte Spur entfernen');
  mitSymbol(stimmenzahl?.querySelector('#seq-stimme-dazu'),'plus','Spur','Eine Spur hinzufügen und ihren Klang wählen');
  // Der Klick wird hier gemerkt; sobald die Engine die neue Zahl meldet, übernimmt
  // der Editor den Klangstand ins Projekt, und die neue Zeile wird gewählt. Kommt
  // sie aus dem Reiter „Klänge“, trägt sie gleich den dort gewählten Klang
  // (`klang`).
  let stimmenWunsch = null, letzteAnzahl = 4;
  for (const [id, richtung] of [['#seq-stimme-dazu', 1], ['#seq-stimme-weg', -1]]) {
    stimmenzahl?.querySelector(id)?.addEventListener('click', () => { stimmenWunsch = {vorher:letzteAnzahl, richtung}; });
  }
  const notenband=rollfenster.querySelector('.seq-notenband');
  if(notenband){
    notenkopf.append(notenband);
    const symbole={Kopieren:['kopie','Auswahl kopieren (Strg+C)'],'Einfügen':['einfuegen','An der Einfügemarke einfügen (Strg+V)'],
      Duplizieren:['doppeln','Auswahl dahinter verdoppeln (Strg+D)'],Entfernen:['weg','Auswahl entfernen (Entf)']};
    for(const k of notenband.querySelectorAll('.seq-notenaktionen button')){
      const s=symbole[k.textContent];if(s)mitSymbol(k,s[0],'',s[1]);
    }
  }
  for (const k of karte.querySelectorAll('.seq-step-band button, .seq-notenband button, .seq-musteraktionen button')) {
    if (k.dataset.nurSymbol === 'true' || !k.getAttribute('aria-label')) continue;
    if ([...k.textContent.trim()].length <= 2) k.classList.add('seq-zeichenknopf');
  }
  // Im Dokument hängen nur die Karte und die Klangregler der bearbeiteten Spur. Einmal gebaut, behält eine Karte ihre Hörer und
  // Werte (index.js schreibt weiter in sie); eingehängt wird beim Wechsel der Spur.
  let eingehaengt = null;
  function spurEinhaengen(nr) {
    if (nr === eingehaengt) return;
    const k = spurKarte(nr); if (!k) return;
    const war = spurKarten[eingehaengt];
    war?.spur.remove(); war?.feld.remove();
    spuren.append(k.spur); kanalHost.append(k.feld);
    eingehaengt = nr;
  }
  if(projekt.istOffen())oeffneStudio();
  for (const taste of karte.querySelectorAll('.seq-taste[data-ausserhalb="true"]')) {
    seqSperrHinweis(taste,'Außerhalb des spielbaren Tonumfangs – mit den Oktavknöpfen in den spielbaren Bereich wechseln.');
  }
  // Der Reiter „Klänge“ baut sich selbst und braucht seine Titel (ganze Namen); er steht hier schon, wenn er beim Start offen ist.
  // Ebenso das Raster: Über den Spuren stehen nur Zeichen, und ohne Titel sagte keines, was es tut.
  ohneTitel(karte, '.kl,.seq-schrittraster,.seq-projektflaeche');
  // Der Griff des Docks und die Zeichen der Kopfzeile nennen sich beim Zeigen; gesetzt nach dem Aufräumen der Titel oben.
  dock.griff.title = 'Höhe ziehen, Doppelklick: normal oder halb';
  for (const k of knoepfe.values()) k.title = k.dataset.hinweis;
  for (const k of [musterMehr, pegelKnopf, tastenKnopf]) k.title = k.getAttribute('aria-label') ?? '';
  // Ebenso die Bilder ohne Wort: Export im Kopf, Mitlaufen und Spurkontext in der Reiterzeile.
  exportKnopf.title = EXPORT_SATZ;
  mitlaufenWahl.title = mitlaufenFeld.getAttribute('aria-label');
  spurKontext.title = spurKontext.getAttribute('aria-label');
  // Die Hauptsperre steht ständig am Muster. Normale Werkzeuggrenzen stehen
  // beim Zeigen zusätzlich als kurze Zeile unmittelbar am Werkzeugband.
  for (const bereich of karte.querySelectorAll('.seq-step-band,.seq-notenband,.seq-stimmenzahl,#seq-klaviatur-huelle')) {
    const hinweis=baue('span','seq-werkzeugsperre');hinweis.hidden=true;hinweis.setAttribute('role','status');
    bereich.after(hinweis);
    const zeigen=e=>{
      const knopf=e.target.closest('button'), text=knopf?.dataset.seqSperrhinweis??'';
      hinweis.textContent=text;hinweis.hidden=!text;
      // Unter dem Auslöser, unter seinem Namensschild, in die Fläche geklemmt; die Blase liegt über dem Inhalt und
      // schiebt nichts.
      const rahmen=hinweis.offsetParent?.getBoundingClientRect?.();
      if(!text||!rahmen||!knopf.getBoundingClientRect)return;
      const r=knopf.getBoundingClientRect(), breite=hinweis.getBoundingClientRect().width;
      hinweis.style.left=`${Math.max(0,Math.min(r.left-rahmen.left,rahmen.width-breite-4))}px`;
      hinweis.style.top=`${r.bottom-rahmen.top+30}px`;
    };
    bereich.addEventListener('pointerover',zeigen);bereich.addEventListener('focusin',zeigen);
    bereich.addEventListener('pointerleave',()=>{hinweis.hidden=true;});
    bereich.addEventListener('focusout',()=>{hinweis.hidden=true;});
  }
  waehleAnsicht('beat');
  if(quellziel||quellfehler){
    const wahl=finde('#seq-editor-deck');
    // Beim Aufbau enthält das Menü erst Global. Der vorhandene Statusweg
    // wendet die Adresse nach der ersten wirklichen Deckliste an; ein zu
    // frühes Setzen auf ein fehlendes <option> verlöre den Deckbezug.
    if(quellziel)document.body.dataset.samplerWunsch=quellziel.adresse;
    if(wahl&&quellziel&&[...wahl.options].some(o=>o.value===(quellziel.adresse==='global'?'':quellziel.adresse))){
      wahl.value=quellziel.adresse==='global'?'':quellziel.adresse;wahl.dispatchEvent(new Event('change',{bubbles:true}));
    }
    oeffneStudio({fest:true});waehleAnsicht('noten',true);
  }
  // Notenquellen aus dem Schnitt in diesem Pult. Der Schnitt fragt über einen
  // BroadcastChannel; dieses Pult meldet sich, nimmt genau den an es gerichteten
  // Auftrag an und zeigt die Noten im Studio — dieselben Schritte wie `?seqQuelle=`
  // beim Laden.
  const quellkanal = typeof BroadcastChannel === 'function' ? new BroadcastChannel(SEQ_QUELLKANAL) : null;
  const pultKennung = globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random()}`;
  quellkanal?.addEventListener('message', e => {
    const m = e.data ?? {};
    if (typeof m.id !== 'string') return;
    // Das Einzelfenster eines anderen Panels wird nicht zum Studio.
    const einzel = document.body?.dataset?.einzelfenster;
    if (einzel && einzel !== 'sequenzer') return;
    if (m.art === 'wer') { quellkanal.postMessage({art:'hier', id:m.id, pult:pultKennung}); return; }
    if (m.art !== 'oeffnen' || m.pult !== pultKennung) return;
    try {
      const ziel = seqQuellzielPruefen(m.ziel);
      editor.quelleSetzen(ziel);
      document.body.dataset.samplerWunsch = ziel.adresse;
      const wahl = finde('#seq-editor-deck'), wert = ziel.adresse === 'global' ? '' : ziel.adresse;
      if (wahl && [...wahl.options].some(o => o.value === wert) && wahl.value !== wert) {
        wahl.value = wert; wahl.dispatchEvent(new Event('change', {bubbles:true}));
      }
      oeffneStudio({fest:true}); orteDerSeite()?.zeige('studio'); waehleAnsicht('noten', true);
      quellkanal.postMessage({art:'angenommen', id:m.id, pult:pultKennung});
    } catch (fehler) {
      quellkanal.postMessage({art:'abgelehnt', id:m.id, pult:pultKennung, grund:fehler?.message ?? String(fehler)});
    }
  });
  function bildMelden() {
    if (!ebene && !bildHoerer.size) return;
    const b = ebeneBild();
    ebene?.zeichne(b);
    for (const h of bildHoerer) h(b);
  }
  let dockMarke = '', projektOffen = null;
  /** Die gewählte Spur im Dock: neu, wenn Spur, Gerät, Rolle oder Projekt wechselt, `erzwungen` auch sonst. */
  function dockFolgt(nr, erzwungen = false) {
    const g = geraetDerSpur(nr);
    const marke = `${nr}|${g?.t.geraet.id ?? ''}|${g?.t.rolle ?? ''}|${ebeneProjekt ?? ''}|${!!ebene}`;
    if (marke === dockMarke && !erzwungen) return;
    dockMarke = marke; dock.auswahl(nr, {neu: true});
  }
  function zeichneProjekt() {
    const name = editor.projektName?.() ?? '';
    // Derselbe lesbare Name wie in der Liste darunter.
    const deck = studio.adresse(), voll = `${deck === 'global' ? '' : `Deck ${deck.toUpperCase()} · `}${seqProjektAnzeige(name) || 'Projekt öffnen'}`;
    // Verglichen wird der Name der Datei: Zwei Stücke aus derselben Minute heißen hier gleich, und die Klappe bliebe über dem neuen offen.
    const marke = `${deck}|${name}`;
    if (marke === projektOffen) return;
    if (projektOffen !== null && name) { if (klappeBleibt) klappeBleibt = false; else projektKlappe.zu(); }
    projektOffen = marke;
    projektWort.hadesName = !!name && seqProjektAnzeige(name) === name; // eigene Namen bleiben (js/sprache.js), „Ohne Namen, 20:14“ wird übersetzt
     projektWort.textContent = voll; projektKnopf.setAttribute('aria-label', `Projekt: ${voll}`); projektKnopf.dataset.leer = String(!name);
  }
  return {
    darfStimmeWechseln: () => editor.darfWechseln(),
    /** Die Engine trägt einen neuen Klang, der ins Stück gehört: ein Sample von der Pultseite. */
    klangGeaendert: () => editor.klangGeaendert?.(),
    oeffnen:oeffneStudio,
    // Für den Weg über die Kopfleiste (index.js, `arbeitsbereich.js`).
    verlassen,
    /** Der Fokus im offenen Studio: an `ziel`, wenn es noch da ist. War er nirgends, hören die Tasten auch so. */
    fokus: ziel => { if (ziel && ziel !== document.body && karte.contains(ziel) && ziel.getClientRects().length) ziel.focus({preventScroll:true}); else document.activeElement?.blur?.(); },
    offen:studioOffen,
    /** Zeigt einen Reiter des Docks, für die Wege aus dem Pult. */
    reiter: id => dock.waehle(id),
    /** Die mitgelieferten Stücke: wie viele es sind (ohne sie steht im Pult keine Taste), und der Weg zu ihnen. */
    startprojekte: {anzahl: () => editor.startprojekte?.anzahl ?? Promise.resolve(0), zeigen: startZeigen},
    ereignis: e => {
      ausgebenSeite?.ereignis(e);
      if (e.type === 'status') { letzterStatus = e; for (const h of statusHoerer) h(e); }
      if (e.type === 'seqGeraetWerte') ebene?.werteEmpfangen(e);
      fahrten.ereignis(e);
      return editor.ereignis(e);
    },
    verbindungReset: () => {geraeteNachholen();fahrten.verbindungReset();objektAktionen?.verbindungReset();ausgebenSeite?.verbindungReset();editor.verbindungReset();},
    noteGesendet: b => { if (fahrten.gesendet(b) !== false) rueckschau.gesendet(b); return editor.noteGesendet(b); },
    /** Das Stück auf einem Deck des Pults, dazu der Katalog für die Farben seiner Spuren. */
    amDeck: Object.assign(editor.amDeck ?? {}, {katalog: () => geraeteRack.katalog?.() ?? null}),
    /** Das schlanke Bild des Pults: nur Abspielköpfe und Laufband. */
    zeichneKopf: status => { editor.zeichneKopf(status); bildMelden(); },
    /** Ob das Studio zu sehen ist und spielt; `pult-bildart.js` zeichnet dann jedes Bild. */
    spielt: () => editor.spielt(),
    /**
     * `sperrgrund` sagt, warum `bedienbar` falsch ist (`getrennt`, `ohneAudio`, `deckOhneSequenzer`); `deck` ist die gewählte
     * Adresse (leer für Global), `kanal` der Kanal, auf den der globale Sequenzer geht (ab 1; 0: Summe); `audio` ist der
     * Audioteil des Berichts. Alles reicht index.js herein.
     */
    zeichne(status, {bedienbar, stimme, sperrgrund = null, deck = '', kanal = 0, audio = null}) {
      editor.zeichne(status,bedienbar,sperrgrund);
      const anzahl = status?.stimmen ?? 4;
      // Logik, kein Bild: Eine neue Stimme wird gewählt, auch wenn das Studio
      // gerade verborgen ist.
      if (stimmenWunsch && anzahl !== stimmenWunsch.vorher) {
        const {richtung, klang, steht, da} = stimmenWunsch; stimmenWunsch = null;
        // Kam die Spur mit ihrem Klang aus dem Projekt, ist nichts zu übernehmen: Das wäre ein zweiter Rückgängig-Schritt. Kommt
        // gleich eine Datei auf sie (`da`), sichert erst die, aus demselben Grund.
        if (!steht && !da) editor.klangGeaendert();
        if (richtung > 0 && waehleKanal(anzahl - 1)) {
          spurEinhaengen(anzahl - 1);
          const wahl = klang ? klangwahl(anzahl - 1) : null;
          if (wahl) { wahl.value = klang; wahl.dispatchEvent(new Event('change', {bubbles: true})); }
          else if (!da) dock.waehle('klaenge');
        }
        da?.(anzahl - 1);
      }
      letzteAnzahl = anzahl;
      // Verborgen kein Bild: Wird die Fläche sichtbar, meldet ihr Beobachter es
      // (`flaecheMerker`), und das nächste volle Bild holt alles nach.
      if (!projekt.istOffen()) return;
      // Auch nach geladener Quelle sichtbar: deaktivierte Regler allein erklären einen späteren Verbindungs-/Audioausfall
      // nicht. Ein Deck ohne eigenen Sequenzer ist aber kein Audioausfall: Die Lampe sagt, wie es um den Ton steht; warum die
      // Muster ruhen, sagt die Sperrzeile.
      const ton = tonStand(audio), tonBereit = (!!bedienbar || sperrgrund === 'deckOhneSequenzer') && !ton.weg;
      const lampe = sperrgrund === 'getrennt' ? 'Keine Verbindung' : !tonBereit ? 'Gerät weg'
        : ton.fehlt ? `${geraetKurz(ton.fehlt)} fehlt` : 'Audio bereit';
      const lage = tonBereit && ton.fehlt ? 'ersatz' : String(tonBereit);
      if (engineStand.dataset.bereit !== lage) {
        engineStand.dataset.bereit = lage;
        if (lage === 'ersatz') engineStand.title = `Der Ton läuft auf ${ton.geraet ?? 'einem anderen Gerät'} und geht zurück auf ${ton.fehlt}, sobald es wieder da ist und nichts läuft.`;
        else engineStand.removeAttribute('title');
      }
      if (engineStand.textContent !== lampe) engineStand.textContent = lampe;
      // Unter 1500 px steht bei bereitem Audio nur der Punkt; das Wort erscheint beim Zeigen.
      if (engineStand.dataset.wort !== lampe) engineStand.dataset.wort = lampe;
      const deckAdresse = typeof deck === 'string' && /^[a-p]$/.test(deck) ? deck : '';
      // Wo ein Fader im Pult gilt, wirken Regler, Rad und „Satt“ nicht. Die Ausgabewahl bleibt beim Kanal stehen: Sie ist der Weg
      // zurück.
      const aufDeck = !deckAdresse && kanal ? `Deck ${String.fromCharCode(64 + kanal)}` : '';
      const woanders = deckAdresse ? `Deck ${deckAdresse.toUpperCase()} klingt über seinen Kanalzug im Pult` : aufDeck ? `Das Stück liegt auf ${aufDeck}: Lautstärke am Fader im Pult` : '';
      if (ausgabe && ausgabe.hidden !== !!deckAdresse) ausgabe.hidden = !!deckAdresse;
      if (lautstaerke && lautstaerke.hidden !== !!woanders) lautstaerke.hidden = !!woanders;
      hoerblock?.woanders(woanders, aufDeck);
      if (nurGlobal.hidden !== !woanders) nurGlobal.hidden = !woanders;
      if (nurGlobal.textContent !== woanders) nurGlobal.textContent = woanders;
      const projektstand = editor.zustand();
      const bereit = projektstand.bereit;
      ausgebenSeite?.zeichne(bedienbar, bereit);
      zeichneExport();
      if (buehneKnopf.disabled === bereit) buehneKnopf.disabled = !bereit;
      if (ladebereich.hidden !== bereit) ladebereich.hidden = bereit;
      if (inhalt.hidden === bereit) inhalt.hidden = !bereit;
      if (inhalt.inert === bereit) inhalt.inert = !bereit;
      const laedt = String(projektstand.laedt);
      if (mitte.getAttribute('aria-busy') !== laedt) mitte.setAttribute('aria-busy', laedt);
      if (!bereit) {
        // Ein Deck ohne Sequenzer und eine getrennte Leitung haben eigene Sätze und eigene
        // Auswege.
        const [text, ursache, hilfe] = sperrgrund === 'deckOhneSequenzer'
          ? ['Kein Sequenzer auf diesem Deck', 'Ein Deck spielt eigene Muster erst, wenn es als Sequenzer genutzt wird.',
            'Am Projektnamen „Deck als Sequenzer nutzen“ wählen oder „Bearbeiten“ auf „Global“ stellen.']
          : !bedienbar && sperrgrund === 'getrennt'
            ? ['Keine Verbindung zur Engine', 'Die Oberfläche verbindet sich von selbst wieder; das Projekt bleibt erhalten.',
              'Bleibt die Verbindung weg, im Pult nachsehen, ob die Engine läuft.']
            : !bedienbar
              ? ['Audio-Engine nicht bereit', 'Der Sequenzer wartet auf eine verbundene Audio-Engine.',
                'Über „Pult“ oben die Verbindung und Audioausgabe prüfen.']
              : [projektstand.laedt ? 'Notenprojekt wird geladen' : 'Sequenzer nicht bereit', projektstand.meldung,
                'Oben links am Projektnamen ein Projekt öffnen.'];
        if (ladetitel.textContent !== text) ladetitel.textContent = text;
        if (lademeldung.textContent !== ursache) lademeldung.textContent = ursache;
        if (ladehilfe.textContent !== hilfe) ladehilfe.textContent = hilfe;
        // Ein schon laufender Projektwechsel sperrt auch den Rückweg bis
        // zur Antwort/Frist. Währenddessen keinen nicht nutzbaren Weg nennen.
        ladehilfe.hidden = projektstand.laedt;
        ladeOeffnen.hidden = projektstand.laedt || !bedienbar;
      }
      if(bpm){
        if(tempo.disabled!==bpm.disabled)tempo.disabled=bpm.disabled;
        // Trägt ein Muster ein eigenes Tempo, steht hier das des gezeigten, und das Feld sagt, wem es gilt.
        const gezeigt=editor.tempoGezeigt?.()??null,wert=String(gezeigt?.bpm??Number(bpm.value)/10);
        if(document.activeElement!==tempo&&tempo.value!==wert)tempo.value=wert;
        const name=gezeigt?.nr?`Tempo von Muster ${gezeigt.nr} in BPM`:'Tempo in BPM';
        if(tempo.getAttribute('aria-label')!==name){tempo.setAttribute('aria-label',name);tempo.title=gezeigt?.nr?`${name}. ${tempoSatz}`:tempoSatz;}
      }
      // Nur die Karte im Dokument: die der gewählten Spur. Jeder Wert nur, wenn er sich ändert.
      const dockWartet = !!editor.dockWartet?.();
      if (!dockWartet) spurEinhaengen(stimme);
      const tonAus = !bedienbar || !bereit || projektstand.status!=='idle', k = spurKarten[stimme];
      if (k) {
        const {spur, auswahl, feld, tonhoehe} = k, versteckt = stimme >= anzahl;
        if (spur.hidden !== versteckt) spur.hidden = versteckt;
        if (feld.hidden !== versteckt) feld.hidden = versteckt;
        if (auswahl.disabled !== (!bedienbar || versteckt)) auswahl.disabled = !bedienbar || versteckt;
        if (tonhoehe.disabled !== tonAus) tonhoehe.disabled = tonAus;
        if (document.activeElement!==tonhoehe && tonhoehe.dataset.wartet!=='true') {
          const wert=String(editor.kanalTonhoehe(stimme));
          if (tonhoehe.value !== wert) tonhoehe.value=wert;
        }
      }
      zeichneVerlauf();
      zeichneStand();
      // Werte aus der Mischung kommen ohne Ereignis: Knöpfe und Vertreter folgen im Bild (schreiben nur bei Änderung).
      // Nur, was im Dokument hängt: Von den Karten ist es die der gewählten Spur (`spurEinhaengen`), und beim Wechsel
      // hängt die neue schon.
      zeichneDrehregler(drehHuellen.filter(h => h.isConnected !== false));
      for (const v of vertreter) if (v.feld.isConnected !== false) zeichneVertreter(v);
      if (ebene) {
        const name = editor.projektName?.() ?? null;
        if (name !== ebeneProjekt) { ebeneProjekt = name; ebene.projektGewechselt(name); }
      }
      bildMelden(); abschnitteKnopf();
      if (!dockWartet) dockFolgt(stimme);
      zeichneProjekt(); kachelnPruefen();
      const klangname = spurName(stimme);
      const name = `${String(stimme + 1).padStart(2,'0')}  ${klangname}`;
      if (dockTitel.textContent !== name) dockTitel.textContent = name;
      const kontextNr = String(stimme + 1).padStart(2,'0');
      if (spurKontextNr.parentNode === spurKontext) { if (spurKontextNr.textContent !== kontextNr) spurKontextNr.textContent = kontextNr; }
      else { const kontext = `Spur ${kontextNr} zeigen`; if (spurKontext.textContent !== kontext) spurKontext.textContent = kontext; }
      const kontextLabel = `Gewählte Stimme zeigen: Spur ${name}`;
      if (spurKontext.getAttribute('aria-label') !== kontextLabel) { spurKontext.setAttribute('aria-label', kontextLabel); spurKontext.title = kontextLabel; }
      spurKontext.disabled = !bereit;
      const pianoname = `Piano Roll — ${name}`;
      if (notentitel.textContent !== pianoname) notentitel.textContent = pianoname;
    },
  };
}
