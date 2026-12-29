import { ruesteDomRolle, SEQ_NOTEN_GEOMETRIE } from './rolle-dom.js';
import { erstelleRolle, RASTER_WAHL, tickVon, PPQ, TASTE_PX, LINEAL_PX, xAusTick, tickAusX, pxJeTick, BILD_SCHRITT,
  ART_GEIST, ART_GEWAEHLT, AKZENT_AB, saeulenBreite, saeulenTreffer } from './rolle-kern.js';
import { bindeGesten, wendeAn, ablageAus, einfuegen, feldWert, feldSetzen, leseEingabe, FELDER, auswahlText,
  anschlag, streicheAnschlag, strichNoten, doppelStelle, rahmenIds, geraetAenderung, TROMMEL_TON } from './rolle-gesten.js';
import { rolleAusMuster } from './piano-roll-quelle.js';
import { ziehe } from './ziehen.js';
import { seqSperrHinweis } from './seq-sperrhinweis.js';
import { seqStartpunktText } from './seq-startpunkt.js';
import { leseFarben, rastVon, zeichneZeitraster } from './rolle-zeichner.js';
import { erstelleRollenklang } from './rolle-klang.js';
import { istVerborgen, sichtVon } from './sicht-melder.js';
import { erstelleChanceBahn } from './rolle-chance.js';
import { hatZufall } from './noten-wurf.js';
import { fahrtBereich } from './seq-fahrtbahn.js';
import { familieVon } from './seq-fahrt-modell.js';
import { stueckTonart, tonartBeobachten, tonartName, tonartVon } from './tonart.js';
import { seqSchrittName } from './seq-schrittraster.js';
import { zuegeVon } from './seq-mixer-modell.js';
import { erstelleKreisklammer } from './seq-kreis.js';
import { schlagWort } from './schlag-name.js';
import { STIMMFARBEN, notenFarbe } from './seq-geraete-rack.js';
import { symbol } from './symbole.js';

/**
 * Die Farbe der bearbeiteten Spur für ihre Noten, nach derselben Regel wie im Rack: die Familie ihres Geräts, eine freie
 * Spur in der Stimmfarbe ihres Platzes.
 */
export function spurFarbeVon(spuren, trackId) {
  const k = (spuren ?? []).findIndex(s => s.id === trackId);
  if (k < 0) return '';
  const fam = geraetVon(spuren[k]) && familieVon(spuren[k]);
  return `var(--${notenFarbe(fam ? `familie-${fam}` : STIMMFARBEN[k % 8])})`;
}

/** Für Proben: die Maße, mit denen Zeiger in Tonhöhe und Zeit umgerechnet werden. */
export { SEQ_NOTEN_GEOMETRIE };

/**
 * Die Rolle, die der Wirt ohne `aendernTeil` zum Schreiben bekommt. Unberührte Noten bleiben dieselben Objekte
 * (`verweis`): Daran erkennt der Schreibweg ohne Vergleich, was sich nicht geändert hat (`notenTeilAusRolle`).
 */
export function rolleMitAenderung(q, noten, zaehler = 0) {
  const r = rolleAusMuster({id: q.muster.id, notes: noten, length: q.muster.length}, q.ppq ?? q.rolle.ppq,
    q.trackId, q.rolle.idBasis, {verweis: true});
  return {...q.rolle, noten: r.noten, zaehler: Math.max(q.rolle.zaehler ?? 0, zaehler)};
}

/** Gespeicherte Wahl: In der Bahn unter der Rolle stehen Chancen (`chance`) oder Fahrten (`an`) statt Anschlägen (Vorgabe). */
const FAHRT_SCHLUESSEL = 'hades-rolle-fahrten';
/** Gerätestimmen und ihre Art in der Rolle: Trommeln bekommen die Trommelansicht, Charon und Lethe das Gleiten. */
const TROMMELSTIMMEN = new Set(['drumkick', 'drumsnare', 'drumtom', 'drumrim', 'drumclap', 'drumbell', 'drumcymbal', 'drumhat',
  'vcokick', 'kickrumble', 'vcosnare', 'roomclap', 'vcotom', 'threerim', 'tablehat', 'tablecymbal']);
const TONSTIMMEN = new Set(['acidladder', 'monoota', 'supersawpoly', 'bankpoly', 'wavepoly', 'tensionstring', 'phasepoly']);
/** Klangarten, deren Note eine Tonhöhe trägt, ohne Gleiten. Der Chor (`bankpoly`) bindet überlappende Noten und steht darum oben. */
const TONARTEN = new Set(['fxsweep', 'fxtone', 'fximpact', 'tuttipoly', 'slicepoly']);
export function geraetVon(spur) {
  const name = spur?.content?.instrument?.name;
  // Das Schlagwerk (Asphodelos) spielt aus derselben Klangbankstimme wie Chor und Streicher, ist aber ein Trommelgerät.
  const schlagwerk = name === 'bankpoly' && familieVon(spur) === 'trommeln';
  const art = schlagwerk || TROMMELSTIMMEN.has(name) ? 'trommel' : TONSTIMMEN.has(name) ? 'acid' : TONARTEN.has(name) ? 'ton' : null;
  if (!art) return null;
  // `geraetId` nennt die Quelle aus der Geräteliste (`seqQuelle`). Ohne sie gilt die Form neuer Gerätespuren
  // `geraet:<id>:<rolle>`, sonst steht die Spur für sich.
  const m = /^(geraet:[^:]+):/.exec(String(spur.id ?? ''));
  return {art, id: spur.geraetId ?? (m ? m[1] : String(spur.id))};
}

/**
 * Die Zeilen der Trommelansicht für die bearbeitete Spur: alle Trommelspuren desselben Geräts in der Reihenfolge des
 * Racks (`[{trackId, name}]`), sonst `null`. Ein Wirt kann sie mit `zeilen` vorgeben.
 */
export function trommelZeilen(spuren, trackId) {
  const eigen = spuren?.find(s => s.id === trackId);
  const g = geraetVon(eigen);
  if (g?.art !== 'trommel') return null;
  return spuren.filter(s => { const h = geraetVon(s); return h?.art === 'trommel' && h.id === g.id; })
    .map(s => ({trackId: s.id, name: s.name || s.id}));
}

/**
 * Die Piano Roll des Studios. Einstieg für beide Wirte (`seq-editor-projekt.js`, `seq-abschnitte.js`). Im Browser
 * zeichnet sie auf dem Kern, ohne Leinwand (die Modellproben in Node) ist sie die DOM-Rolle aus `rolle-dom.js`.
 */
export function ruesteSeqNotenraster(host, optionen) {
  const leinwand = typeof HTMLCanvasElement === 'function' && typeof ResizeObserver === 'function';
  return leinwand && !optionen.dom ? ruesteLeinwandRolle(host, optionen) : ruesteDomRolle(host, optionen);
}

function ruesteLeinwandRolle(host, {aendern, aendernTeil = null, verlauf, vorhoeren = () => {}, schreibstatus, auftragsphase,
  mitlaufen = () => true, startpunktSetzen = () => {}, ansicht: ansichtVorgabe = null, zeilen: zeilenVorgabe = null,
  fahrten: fahrtQuelle = null, waehleStimme = null, projekt: dasStueck = () => fahrtQuelle?.projekt?.() ?? null, kreis = null}) {
  const el = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className: klasse, textContent: text});
  let q = null, noten = [], zaehler = 0, adresse = null, signatur = '', quelleWartet = null;
  let gesperrt = true, pending = false, fehler = null, geste = false, entwurf = false;
  let notenStand = 0, ablage = null, einsetzTick = 0, dauerTicks = 0, startSchritt = null, auswahlStand = '', standText = '';
  const band = el('div', 'seq-notenband');
  const werkzeuge = el('div', 'seq-notenwerkzeuge');
  werkzeuge.setAttribute('role', 'group'); werkzeuge.setAttribute('aria-label', 'Notenwerkzeug');
  const knopf = (name, tat, gruppe = band) => {
    const k = el('button', 'knopf knopf-still knopf-schmal', name);
    k.type = 'button'; k.addEventListener('click', tat); gruppe.append(k); return k;
  };
  /** Ein Symbolknopf ohne Wort: Name und Taste stehen in `title` und `aria-label`, auf dem Knopf nur das Bild. */
  const symbolKnopf = (sym, name, tat, gruppe = band, taste = '') => {
    const k = knopf('', tat, gruppe);
    // `seq-zeichenknopf`: Das Studio nimmt beim Rüsten alle `title` und nennt solche Knöpfe beim Zeigen selbst.
    k.classList.add('seq-rollensymbol', 'seq-zeichenknopf'); k.dataset.nurSymbol = 'true';
    k.append(symbol(sym, 16));
    if (taste) k.setAttribute('aria-keyshortcuts', taste);
    k.setAttribute('aria-label', name); k.title = taste ? `${name} (${taste})` : name;
    return k;
  };
  let werkzeug = 'zeichnen';
  const werkzeugKnoepfe = new Map();
  for (const [id, sym, name, taste] of [['zeichnen', 'stift', 'Zeichnen', 'W'], ['auswaehlen', 'zeiger', 'Auswählen', 'E'],
    ['loeschen', 'radierer', 'Radieren', 'R']]) {
    const k = symbolKnopf(sym, name, () => { if (!geste) { werkzeug = id; aktualisiere(); rolle.fokus(); } }, werkzeuge, taste);
    k.dataset.werkzeug = id;
    werkzeugKnoepfe.set(id, k);
  }
  const rasterLabel = el('label', 'seq-notenrasterwahl');
  rasterLabel.title = 'Raster';
  rasterLabel.append(symbol('magnet', 16));
  const rasterWahl = el('select', ''); rasterWahl.setAttribute('aria-label', 'Zeitraster der Piano Roll');
  for (const {kennung, name} of RASTER_WAHL) { const o = el('option', '', name); o.value = kennung; rasterWahl.append(o); }
  let rasterKennung = '1/16';
  rasterWahl.value = rasterKennung;
  rasterWahl.addEventListener('change', () => { if (!geste) { rasterKennung = rasterWahl.value; rolle.neuZeichnen(); } });
  rasterLabel.append(rasterWahl); band.append(werkzeuge, rasterLabel);
  // Ton- oder Trommelansicht: nur für Spuren eines Trommelgeräts zu sehen; Vorgabe ist dort die Trommelansicht. Ein
  // Zweierschalter aus Symbolen: Klaviatur = Tonansicht, alle Spuren = eine Zeile je Instrument.
  let ansichtWahl = ansichtVorgabe, zeilenListe = null, spurenGeraet = [];
  const ansichtKnopf = el('div', 'seq-notenwerkzeuge seq-ansichtwahl');
  ansichtKnopf.setAttribute('role', 'group'); ansichtKnopf.setAttribute('aria-label', 'Ansicht der Piano Roll');
  ansichtKnopf.dataset.ansichtWahl = '';
  ansichtKnopf.hidden = true;
  band.append(ansichtKnopf);
  const ansichtKnoepfe = new Map();
  for (const [id, sym, name] of [['ton', 'klaviatur', 'Tonansicht mit Klaviatur'], ['trommel', 'allespuren', 'Trommelansicht, eine Zeile je Instrument']]) {
    const k = symbolKnopf(sym, name, () => {
      if (geste || !zeilenListe || rolle.ansicht() === id) return;
      ansichtWahl = id;
      rolle.setzeAnsicht(ansichtWahl); rolle.setzeAuswahl([]); auswahlStand = ''; aktualisiere(); rolle.fokus();
    }, ansichtKnopf);
    k.dataset.ansicht = id; ansichtKnoepfe.set(id, k);
  }
  // Noten der anderen Kanäle: per Vorgabe aus; eingeschaltet ein gedämpfter Faden in ihrer Farbe, der keinen Klick fängt.
  let geister = false;
  const geisterLabel = el('label', 'seq-notengeister schalter');
  geisterLabel.title = 'Noten der anderen Kanäle gedämpft zeigen';
  const geisterFeld = el('input', ''); geisterFeld.type = 'checkbox';
  geisterFeld.setAttribute('aria-label', 'Noten der anderen Kanäle gedämpft einblenden');
  geisterFeld.addEventListener('change', () => { geister = geisterFeld.checked; rolle.neuZeichnen(); });
  geisterLabel.append(geisterFeld, symbol('allespuren', 16));
  const aktionen = el('div', 'seq-notenaktionen'); band.append(aktionen);
  // Rückgängig und Wiederholen stehen im Kopf des Studios (dasselbe Projekt) und auf Strg+Z/Y; die Rolle hat kein
  // zweites Paar. Quantisieren steht sichtbar bei den Taten, mit seiner Taste Q.
  const quantisieren = symbolKnopf('quantisieren', 'Quantisieren: Auswahl, sonst alle Noten, auf das Raster', () => {
    if (!gesperrt && !geste && q) { gesten.quantisiere(); rolle.fokus(); }
  }, aktionen, 'Q');
  const kopieren = knopf('Kopieren', () => befehl('kopieren'), aktionen);
  const einfuegenKnopf = knopf('Einfügen', () => befehl('einfuegen'), aktionen);
  const duplizieren = knopf('Duplizieren', () => befehl('duplizieren'), aktionen);
  const loeschen = knopf('Entfernen', () => entferneAuswahl(), aktionen);
  const zoomOut = symbolKnopf('minus', 'Notenraster verkleinern', () => rolle.zoom(0.8));
  const zoomIn = symbolKnopf('plus', 'Notenraster vergrößern', () => rolle.zoom(1.25));
  const fit = symbolKnopf('stueck', 'Ganzes Muster und eigene Töne einpassen', () => { if (q && !geste) rolle.einpassen(); });

  // Die Bahn unter der Rolle zeigt Anschläge, Chancen oder Fahrten, nie zwei zugleich: dieselbe Zeitachse, ein Platz.
  // Fahrten nur, wo der Wirt eine Quelle gibt.
  let bahnWahl = null, bahnJetzt = 'aus', fahrtFeld = null;
  try { bahnWahl = localStorage.getItem(FAHRT_SCHLUESSEL); } catch { /* gesperrter Speicher */ }
  const fahrtHost = el('div', 'seq-rolle-fahrten'); fahrtHost.hidden = true;
  const bahnGruppe = el('div', 'seq-notenwerkzeuge'), bahnKnoepfe = new Map();
  bahnGruppe.setAttribute('role', 'group'); bahnGruppe.setAttribute('aria-label', 'Bahn unter den Noten');
  for (const [id, sym, name] of [['aus', 'anschlag', 'Anschlag'], ['chance', 'chance', 'Chance und Runde'], ['an', 'kurve', 'Fahrten']]) {
    const k = symbolKnopf(sym, `${name} unter den Noten`, () => { waehleBahn(id); rolle.fokus(); }, bahnGruppe);
    k.title = `${name} unter den Noten (F wechselt)`; k.setAttribute('aria-keyshortcuts', 'F');
    k.classList.add('seq-fahrtknopf'); k.hidden = id === 'an' && !fahrtQuelle;
    bahnKnoepfe.set(id, k);
  }
  function waehleBahn(id) {
    bahnWahl = id;
    try { localStorage.setItem(FAHRT_SCHLUESSEL, id); } catch { /* gesperrter Speicher */ }
    zeigeFahrten();
  }
  function zeigeFahrten() {
    if (!q) return;
    const neu = bahnKnoepfe.get(bahnWahl)?.hidden === false ? bahnWahl : 'aus', an = neu === 'an';
    bahnKnoepfe.get('an').dataset.hat = String(fahrtQuelle?.anzahl?.() > 0);
    if (an && !fahrtFeld) fahrtFeld = fahrtBereich(fahrtHost, fahrtQuelle, {sicht: () => rolle.sicht(), ppq, laenge,
      raster: () => rolle.rasterTicks() || 0, setzeSicht: s => rolle.setzeSicht(s)});
    if (neu !== bahnJetzt) {
      bahnJetzt = neu;
      velocity.hidden = neu !== 'aus'; chance.zeige(neu === 'chance'); fahrtHost.hidden = !an; fahrtFeld?.sichtbar(an);
      rolle.neuZeichnen();
    }
    for (const [id, k] of bahnKnoepfe) k.setAttribute('aria-pressed', String(id === neu));
  }

  // Die Zahlenfelder gelten für jede Auswahl: eine Note zeigt ihren Wert, mehrere gleiche ebenso, verschiedene
  // „gemischt“. „+3“ und „-2“ wirken relativ auf jede gewählte Note.
  const werte = el('div', 'seq-notenwerte');
  const felder = {};
  for (const {name, text} of FELDER) {
    const label = el('label', 'seq-notenwert', text);
    const input = el('input', ''); input.type = 'text'; input.inputMode = 'decimal'; input.autocomplete = 'off';
    input.spellcheck = false; input.dataset.feld = name;
    input.setAttribute('aria-label', `${text} der gewählten Noten, Zahl oder relativ wie +3`);
    input.addEventListener('change', () => feldAendern(name, input));
    input.addEventListener('keydown', e => {
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); auswahlStand = ''; aktualisiere(); rolle.fokus(); }
    });
    label.append(input); werte.append(label); felder[name] = input;
  }

  host.addEventListener('keydown', e => {
    if (e.key.toLowerCase() !== 'f' || e.ctrlKey || e.metaKey || e.altKey || e.repeat || e.target.closest?.('input,select,textarea')) return;
    e.preventDefault(); e.stopPropagation();
    const da = [...bahnKnoepfe.keys()].filter(id => !bahnKnoepfe.get(id).hidden);
    waehleBahn(da[(da.indexOf(bahnJetzt) + 1) % da.length]); rolle.fokus();
  });

  // Die Fläche: die Leinwand des Kerns, darüber nur Striche und Marken, die sich per `transform` bewegen.
  const flaeche = el('div', 'seq-rollenflaeche');
  const rolle = erstelleRolle(flaeche, {
    quelle: () => (q ? {ppq: ppq(), laengeTicks: laenge(), spuren: spurenGeraet, noten, spurId: q.trackId} : null),
    ansicht: 'ton', zeilen: () => zeilenListe,
    geister: () => geister, raster: () => rasterKennung, nachZeichnen, klingt: n => chance.klingt(n),
  });
  flaeche.classList.add('seq-freie-rolle');
  const rahmen = el('div', 'seq-notenrahmen'); rahmen.hidden = true;
  const einsetzMarke = el('span', 'seq-noteneinfuegemarke'); einsetzMarke.setAttribute('aria-hidden', 'true');
  const startMarke = el('span', 'seq-startmarke'), startLinie = el('div', 'seq-startlinie');
  for (const e of [startMarke, startLinie]) { e.hidden = true; e.setAttribute('aria-hidden', 'true'); }
  const ecke = el('span', 'seq-notenecke');
  const anfang = el('button', 'seq-start-anfang', 'Anfang'); anfang.type = 'button'; anfang.hidden = true;
  anfang.setAttribute('aria-keyshortcuts', 'Home'); ecke.append(anfang);
  // Leerzustand: ein Satz in der leeren Fläche, nur bei 0 Noten; er fängt keinen Klick.
  const leer = el('p', 'seq-rolle-leer', 'Klick setzt eine Note'); leer.hidden = true; leer.setAttribute('aria-hidden', 'true');
  flaeche.append(startLinie, startMarke, einsetzMarke, rahmen, ecke, leer);
  // Was kreist, trägt hier dieselbe Klammer wie im Raster.
  const klammer = kreis && erstelleKreisklammer({lineal: flaeche, flaeche, setzen: kreis.setze, aus: kreis.aus,
    hand: (e, gross, klein) => rolle.hand(gross, klein, e.clientX, e.clientY), handWeg: () => rolle.hand(),
    lage: () => {
      const s = q ? rolle.sicht() : null, je = ppq() / 4;
      return s && {x: schritt => TASTE_PX + xAusTick(s, ppq(), schritt * je), links: TASTE_PX, rechts: TASTE_PX + s.breite, rast: pxJeTick(s, ppq()) * ppq() >= 14 ? 4 : 16,
        ende: Math.ceil(laenge() / je), schritt: x => tickAusX(s, ppq(), x - flaeche.getBoundingClientRect().left - TASTE_PX) / je};
    }});

  // Die Übersicht: links die Tonart des Stücks als Schalter der Hinterlegung, rechts das Höhenbild des Musters.
  const ueber = el('div', 'seq-rollen-uebersicht');
  const tonartKnopf = el('button', 'seq-tonart seq-zeichenknopf'); tonartKnopf.type = 'button';
  // Hat das Stück eine Tonart (Reiter Ideen, `tonart.js`), gilt sie und ist zugleich das Schloss: Setzen und Ziehen rasten
  // auf ihre Töne, Alt lässt frei. Ohne sie gilt die aus allen Mustern erkannte, nur als Hinterlegung: dieselbe, mit der
  // auch der Reiter Ideen arbeitet.
  let tonartAn = true, stueck = null, erkannt = {vorschlaege: [], sicher: false};
  tonartKnopf.addEventListener('click', () => { tonartAn = !tonartAn; tonartStellen(); });
  function tonartStellen() {
    const p = dasStueck();
    stueck = tonartVon(p); erkannt = stueckTonart(p);
    const spur = spurenGeraet.find(s => s.id === q?.trackId), tonal = spur?.geraet?.familie !== 'uebergang';
    rolle.setzeSchloss(tonartAn && tonal ? stueck : null); rolle.setzeTonart(tonartAn ? stueck ?? erkannt.vorschlaege[0] : null); zeigeTonart();
  }
  tonartBeobachten(() => { if (host.isConnected) tonartStellen(); });
  function zeigeTonart() {
    const [erste, zweite] = erkannt.vorschlaege, t = rolle.ansicht() === 'trommel' ? null : stueck ?? erste ?? null, name = t ? tonartName(t) : '';
    // Der zweite Vorschlag steht dabei: f-Moll und C phrygisch haben dieselben Töne, nur der Grundton entscheidet.
    const gefunden = `${name} ${erkannt.sicher ? 'erkannt' : 'vermutet, erst wenige Töne'}${zweite ? `, auch möglich: ${tonartName(zweite)}` : ''}`;
    if (tonartKnopf.dataset.name !== name) { tonartKnopf.dataset.name = name; tonartKnopf.replaceChildren(el('span', '', name)); }
    tonartKnopf.disabled = !t; tonartKnopf.dataset.schloss = String(!!(t && stueck && tonartAn));
    const text = !t ? 'Keine Tonart erkannt' : stueck ? (tonartAn ? `${name}: Setzen und Ziehen bleiben in der Tonart, Alt lässt frei` : `${name}: aus, Klick hält Noten in der Tonart`)
      : tonartAn ? `${gefunden}. Ihre Töne sind heller; wählen kannst du sie im Reiter Ideen` : `${gefunden}. Klick hebt ihre Töne hervor`;
    if (tonartKnopf.title !== text) { tonartKnopf.title = text; tonartKnopf.setAttribute('aria-label', text); }
    tonartKnopf.setAttribute('aria-pressed', String(!!t && tonartAn));
  }
  ueber.append(tonartKnopf, rolle.uebersicht);

  // Die Anschlagbahn: eine Leinwand unter der Rolle; ziehen und die Pfeiltasten ändern den Anschlag der Auswahl.
  // Ihr Titel ist das Symbol `anschlag`, die Skala steht in 11 px.
  const velocity = el('div', 'seq-velocity');
  const velocityTitel = el('div', 'seq-velocity-titel');
  velocityTitel.title = 'Anschlag: Ziehen hebt, quer malt, Umschalt zieht gerade';
  const velocityZahl = el('b', 'seq-velocity-zahl');
  velocityTitel.append(symbol('anschlag', 16), velocityZahl);
  const bahn = el('div', 'seq-velocity-viewport seq-velocity-bahn');
  bahn.tabIndex = 0; bahn.setAttribute('role', 'slider'); bahn.setAttribute('aria-valuemin', '1');
  bahn.setAttribute('aria-valuemax', '127'); bahn.setAttribute('aria-orientation', 'vertical');
  bahn.setAttribute('aria-label', 'Anschlag der gewählten Noten');
  const bahnLeinwand = el('canvas', 'seq-velocity-leinwand'); bahnLeinwand.setAttribute('aria-hidden', 'true');
  bahn.append(bahnLeinwand); velocity.append(velocityTitel, bahn);

  // Die Bahn „Chance“: wie oft und in welcher Runde eine Note klingt.
  const chance = erstelleChanceBahn({rolle, fahrten: fahrtQuelle,
    frei: () => !gesperrt && !!q && !geste,
    geste(an) { geste = an; if (!an && quelleWartet) wartendeQuelle(); aktualisiere(); },
    muster: () => fahrtQuelle?.projekt?.()?.patterns?.find(m => m.id === q?.muster.id) ?? q?.muster ?? null,
    spurId: () => q?.trackId, ppq: () => ppq(), laenge: () => laenge(), gewaehlt: () => gewaehlt(),
    eigene: () => eigene().filter(n => n.trackId === q?.trackId),
    schreibe: (a, text) => schreibe(a, text), melde: text => sendeStand(text), unten: () => flaeche.getBoundingClientRect().bottom});

  const stand = el('p', 'seq-notenstand', 'Sequenzerprojekt laden …'); stand.setAttribute('role', 'status');
  host.className = `${host.className} seq-pianoeditor`.trim();
  const notenAnzahl = el('span', 'seq-notenanzahl'), notenZahl = el('span', 'seq-notenzahl');
  notenAnzahl.title = 'Noten in dieser Spur'; notenAnzahl.append(symbol('noten', 16), notenZahl);
  // Stand und Werte der gewählten Noten stehen in der Leiste neben den Taten, nicht in einer eigenen Zeile darunter.
  const fuss = el('div', 'seq-notenfuss'); fuss.append(stand, werte);
  band.append(fuss, bahnGruppe, geisterLabel, zoomOut, zoomIn, fit);
  // Die Spalte links der Rolle: oben Name und Zahl der Noten, daneben an den Tasten das Live-Spektrum der Spur auf den
  // Tonzeilen und ihr Pegel (`rolle-klang.js`).
  const spurspalte = el('div', 'seq-rolle-spurspalte');
  const spurKopf = el('div', 'seq-rolle-spurkopf'), spurName = el('span', 'seq-rolle-spurname');
  spurKopf.append(spurName, notenAnzahl); spurspalte.append(spurKopf);
  const klangbild = erstelleRollenklang(spurspalte, {rolle, flaeche, bahnen: [bahn, chance.wurzel], projekt: () => fahrtQuelle?.projekt?.() ?? null, spur: () => q?.trackId ?? null});
  host.replaceChildren(band, spurspalte, ueber, flaeche, velocity, chance.wurzel, fahrtHost);
  function zeichneSpurspalte(neu) {
    const index = (neu.spuren ?? []).findIndex(s => s.id === neu.trackId);
    const spur = index >= 0 ? neu.spuren[index] : null, stueck = dasStueck();
    // Ein Gerät mit einer Spur heißt hier wie im Rack, im Mixer und im Ablauf („Lethe Bass“, nicht „Bass“); bei einem
    // Trommelgerät steht der Schlag da.
    const zug = spur && stueck ? zuegeVon(stueck, neu.adresse ?? 'global').find(z => z.art === 'geraet' && z.spuren.some(s => s.id === spur.id)) : null;
    const name = zug?.spuren.length === 1 ? zug.name : spur ? schlagWort(seqSchrittName(spur)) : '';
    if (spurName.textContent !== name) spurName.textContent = spurName.title = name;
  }

  const ppq = () => q?.ppq ?? q?.rolle?.ppq ?? PPQ;
  const laenge = () => (q ? tickVon(q.muster.length) : 16 * PPQ);
  /**
   * Was zu einer eben gelegten Zeile zu sagen ist: `{satz, warnt, noten}`. Es steht, bis jemand sie ändert oder etwas anderes da liegt;
   * `noten` sind ihre Kennungen.
   */
  let zeile = null;
  const sendeStand = text => {
    standText = text; if (stand.textContent !== text) stand.textContent = text;
    const art = !zeile || text !== zeile.satz ? '' : zeile.warnt ? 'schlecht' : 'zeile';
    if ((stand.dataset.art ?? '') !== art) { stand.dataset.art = art; stand.title = art ? text : ''; }
  };
  // Bearbeitbar sind die Noten der gezeigten Spur, in der Trommelansicht die aller Zeilen.
  const bearbeitbar = () => new Set(rolle.spuren());
  const eigene = () => { const s = bearbeitbar(); return noten.filter(n => s.has(n.trackId)); };
  const gewaehlt = () => { const s = bearbeitbar(); return rolle.auswahl().map(id => rolle.note(id)).filter(n => n && s.has(n.trackId)); };
  const kennung = () => `${q?.rolle?.idBasis ?? 'ui-note'}:${++zaehler}`;

  const gesten = bindeGesten(rolle, flaeche, {
    aktiv: () => !gesperrt && !!q,
    werkzeug: () => werkzeug,
    werkzeugSetzen: id => { if (!geste && werkzeugKnoepfe.has(id)) { werkzeug = id; aktualisiere(); } },
    aendern: (a, text) => { void schreibe(a, text); },
    melde: text => sendeStand(text || grundText()),
    kennung,
    dauer: () => dauerTicks,
    dauerSetzen: t => { dauerTicks = t; },
    modus: () => (q?.spuren?.find(s => s.id === q.trackId)?.content?.instrument?.noteMode === 'oneShot' ? 'oneShot' : 'gate'),
    vorhoeren: (p, an, silbe) => vorhoeren(p, an, undefined, undefined, silbe),
    geste: laeuft => { geste = laeuft; if (!laeuft && quelleWartet) wartendeQuelle(); aktualisiere(); },
    einsetzen: t => { einsetzTick = t; setzeMarken(); },
    einsetzpunkt: () => einsetzTick,
    befehl,
    kannEinfuegen: () => !!ablage?.noten.length,
    startpunkt: t => startpunktSetzen(t === null ? null : t / (ppq() / 4)),
    rahmenEl: rahmen,
    menueWirt: host,
    geraetTat: (art, ids) => { void geraetTat(art, ids); },
    spurWaehlen: id => { const nr = (q?.spuren ?? []).findIndex(s => s.id === id); return nr >= 0 && !!waehleStimme && waehleStimme(nr) !== false; },
  });

  // Die Notenregeln der Geräte werden erst beim ersten X oder B geladen: Eine Rolle ohne Gerätespur braucht sie
  // nie.
  let regeln = null;
  async function geraetTat(art, ids) {
    try { regeln ??= await import('./geraet-noten.js'); }
    catch { sendeStand('Akzent und Gleiten brauchen die Notenregeln der Beatgeräte (geraet-noten.js), die hier fehlen'); return; }
    const {aenderung, text} = geraetAenderung(regeln, art, noten, ids);
    if (!aenderung) { sendeStand(text); return; }
    await schreibe(aenderung, text);
  }

  const textArt = () => ({name: rolle.ansicht() === 'trommel' ? n => rolle.zeileName(rolle.zeileVon(n.trackId)) : null,
    geraet: n => !!rolle.geraetArt(n.trackId)});
  function grundText() {
    if (!q) return 'Sequenzerprojekt laden …';
    const n = gewaehlt();
    return n.length ? auswahlText(n, ppq(), textArt()) : zeile && eigeneZahl() ? zeile.satz : '';
  }
  /** Die Zahl der bearbeitbaren Noten aus dem Index (je Spur gezählt, nicht je Note). */
  function eigeneZahl() {
    const idx = rolle.index();
    let n = 0;
    for (const id of rolle.spuren()) n += idx.spuren.get(id)?.anzahl ?? 0;
    return n;
  }

  const speichert = () => (schreibstatus ? schreibstatus() : pending);
  const feedback = () => (speichert() ? 'saving' : fehler
    ?? (auftragsphase?.() === 'activating' ? 'activating' : geste || entwurf ? 'draft' : 'idle'));
  let feedbackMarke = null;
  function zeichneFeedback() {
    const status = feedback(), busy = speichert(), phase = auftragsphase?.();
    const marke = `${status}:${geste}:${busy}:${pending}:${phase}`;
    if (marke === feedbackMarke) return;
    feedbackMarke = marke;
    host.dataset.seqStatus = status; host.dataset.seqGesture = String(geste);
    host.setAttribute('aria-busy', String(busy));
    if (pending) sendeStand(busy ? 'Wird gespeichert …' : phase === 'activating'
      ? 'Noten gesichert · Wiedergabe wird vorbereitet …' : 'Auftrag wird vorbereitet …');
  }

  /** Knöpfe, Felder und Stand; nur was sich geändert hat. Läuft nach jedem Bild der Rolle und nach jeder Tat. */
  function aktualisiere() {
    zeichneFeedback();
    // Die Auswahl wird nur gezählt; die gewählten Noten selbst holt erst ein geänderter Stand (Ctrl+A über 10 000 Noten).
    const anzahl = rolle.auswahlMenge().size;
    loeschen.disabled = gesperrt || !anzahl;
    kopieren.disabled = duplizieren.disabled = gesperrt || geste || !anzahl;
    einfuegenKnopf.disabled = gesperrt || geste || !ablage?.noten.length;
    aktionen.dataset.leer = String(!anzahl && !ablage?.noten.length);
    quantisieren.disabled = gesperrt || geste || !q;
    rasterWahl.disabled = gesperrt || geste;
    for (const [id, k] of werkzeugKnoepfe) { k.disabled = gesperrt || geste; k.setAttribute('aria-pressed', String(id === werkzeug)); }
    flaeche.dataset.werkzeug = werkzeug;
    ansichtKnopf.hidden = !zeilenListe;
    const trommelAn = rolle.ansicht() === 'trommel';
    for (const [id, k] of ansichtKnoepfe) { k.disabled = geste; k.setAttribute('aria-pressed', String(id === (trommelAn ? 'trommel' : 'ton'))); }
    felder.pitch.parentElement.hidden = trommelAn;
    felder.silbe.parentElement.hidden = trommelAn || q?.spuren?.find(s => s.id === q.trackId)?.content?.instrument?.name !== 'slicepoly';
    zoomOut.disabled = zoomIn.disabled = fit.disabled = geste || !q;
    // Fuß: Symbol und Zahl der Noten; der Leerzustand steht in der leeren Fläche, nicht als Dauersatz.
    const zahl = q ? String(eigeneZahl()) : '';
    if (notenZahl.textContent !== zahl) notenZahl.textContent = zahl;
    leer.hidden = !q || gesperrt || zahl !== '0';
    for (const [k, text] of [
      [kopieren, 'Keine Noten gewählt – mit Auswählen Noten markieren.'],
      [duplizieren, 'Keine Noten gewählt – mit Auswählen Noten markieren.'],
      [loeschen, 'Keine Noten gewählt – mit Auswählen Noten markieren.'],
      [einfuegenKnopf, 'Zwischenablage leer – Noten wählen und kopieren.']]) {
      seqSperrHinweis(k, k.disabled && !gesperrt && !geste ? text : '');
    }
    flaeche.dataset.auswahl = String(anzahl);
    const marke = `${rolle.auswahlVersion()}:${notenStand}:${gesperrt}:${entwurf}`;
    if (marke !== auswahlStand) {
      auswahlStand = marke;
      const auswahl = gewaehlt();
      werte.hidden = !anzahl;
      for (const {name} of FELDER) {
        const feld = felder[name];
        feld.disabled = gesperrt;
        if (document.activeElement === feld) continue;
        const {wert, gemischt} = feldWert(auswahl, name, ppq()), geerbt = name === 'silbe' && wert === 0;
        feld.value = wert === null || geerbt ? '' : String(wert).replace('.', ',');
        // Ohne eigene Silbe steht blass da, welche die Note mitsingt.
        feld.placeholder = gemischt ? 'gemischt' : geerbt ? String(rolle.silbe(auswahl[0]) || '') : '';
      }
      const anker = rolle.note(rolle.anker());
      velocityZahl.textContent = anker && anzahl ? String(anker.velocity) : '';
      bahn.setAttribute('aria-valuenow', String(anker?.velocity ?? 0));
      bahn.setAttribute('aria-valuetext', anker ? `${anker.velocity}${auswahl.length > 1 ? `, ${auswahl.length} Noten` : ''}` : 'keine Note gewählt');
      // Der Strich am Knopf gilt den Noten, die man hier sieht; würfeln und behalten gelten dem ganzen Muster.
      bahnKnoepfe.get('chance').dataset.hat = String(eigene().some(hatZufall));
      chance.stelle({auswahl, anker: anker ?? null, wuerfelt: noten.some(hatZufall)});
      if (!gesperrt && !geste && !pending) sendeStand(grundText());
    }
  }

  /** Nach jedem Bild: Anschlagbahn, Marken und Knöpfe. Die Lage der Noten kommt aus derselben Bildliste. */
  let bahnFarben = null, bahnBild = null;
  function nachZeichnen(bild) {
    bahnBild = bild;
    zeichneBahn(bild); chance.zeichne(bild);
    zeigeTonart(); fahrtFeld?.sicht();
    setzeMarken(); klangbild.bewegt();
    aktualisiere();
  }
  function zeichneBahn(bild) {
    const breite = bild.sicht.breite, hoehe = bahn.clientHeight, dpr = window.devicePixelRatio || 1;
    if (!(breite > 0 && hoehe > 0)) return;
    const w = Math.round(breite * dpr), h = Math.round(hoehe * dpr);
    if (bahnLeinwand.width !== w || bahnLeinwand.height !== h) {
      bahnLeinwand.width = w; bahnLeinwand.height = h;
      bahnLeinwand.style.width = `${w / dpr}px`; bahnLeinwand.style.height = `${h / dpr}px`;
    }
    bahnFarben ??= leseFarben(bahn);
    const ctx = bahnLeinwand.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, breite, hoehe);
    const f = bahnFarben, rast = rastVon(dpr), raum = bahnRaum(hoehe), kopfY = v => hoehe - v / 127 * raum;
    zeichneZeitraster(ctx, bild, f, 0, hoehe, dpr);
    // Ab 120 schlägt ein Gerät den Akzent: Das Band darüber liegt eine Spur heller, statt einer Linie.
    ctx.globalAlpha = f.hell ? 0.05 : 0.045; ctx.fillStyle = f.schrift; ctx.fillRect(0, 0, breite, rast(kopfY(AKZENT_AB))); ctx.globalAlpha = 1;
    const {anzahl, daten} = bild.noten, eng = bild.sicht.taktPx < 40, meins = bahnEigen();
    // Weit draußen stehen Säulen dichter als Bildpunkte: Dort zeigt die Bahn die Hüllkurve der lautesten Noten.
    if (eng) {
      const huelle = new Float32Array(Math.ceil(breite / 2) + 1);
      for (let k = 0; k < anzahl; k++) {
        const o = k * BILD_SCHRITT, i = Math.floor(daten[o] / 2);
        if (meins(daten, o) && i >= 0 && i < huelle.length) huelle[i] = Math.max(huelle[i], daten[o + 4]);
      }
      ctx.globalAlpha = 0.8; ctx.fillStyle = f.spur; ctx.beginPath();
      for (let i = 0; i < huelle.length; i++) if (huelle[i]) ctx.rect(i * 2, kopfY(huelle[i]), 2, hoehe);
      ctx.fill(); ctx.globalAlpha = 1;
      return;
    }
    const b = saeulenBreite(bild.sicht, dpr);
    // In der Trommelansicht stehen die anderen Stimmen blass dahinter: Heben und Malen gelten der gewählten.
    if (rolle.ansicht() === 'trommel') {
      const andere = new Path2D();
      for (let k = 0; k < anzahl; k++) {
        const o = k * BILD_SCHRITT;
        if (daten[o + 6] === ART_GEIST || meins(daten, o)) continue;
        const y = rast(kopfY(daten[o + 4]));
        andere.rect(daten[o], y, b, hoehe - y);
      }
      ctx.fillStyle = f.schrift; ctx.globalAlpha = f.hell ? 0.13 : 0.16; ctx.fill(andere); ctx.globalAlpha = 1;
    }
    for (const gewaehlteSchicht of [false, true]) {
      const farbe = gewaehlteSchicht ? f.signal : f.spur, kante = (gewaehlteSchicht ? f.signalKante : f.spurKante) ?? farbe;
      const saeulen = new Path2D(), koepfe = new Path2D(), fahnen = new Path2D();
      for (let k = 0; k < anzahl; k++) {
        const o = k * BILD_SCHRITT, art = daten[o + 6];
        if (!meins(daten, o) || (art === ART_GEWAEHLT) !== gewaehlteSchicht) continue;
        const x = daten[o], y = rast(kopfY(daten[o + 4]));
        saeulen.rect(x, y, b, hoehe - y);
        koepfe.rect(x, y, b, rast(2));
        if (daten[o + 2] > b + 2) fahnen.rect(x + b, y, daten[o + 2] - b, rast(1));
      }
      ctx.fillStyle = farbe; ctx.globalAlpha = 1; ctx.fill(saeulen);
      ctx.globalAlpha = 0.55; ctx.fill(fahnen);
      ctx.fillStyle = kante; ctx.globalAlpha = 1; ctx.fill(koepfe);
    }
  }
  /** Die Höhe der Bahn, in der ein Anschlag von 0 bis 127 steht: Oben bleibt Luft für den Kopf der Säule. */
  const bahnRaum = hoehe => Math.max(1, hoehe - 6);
  /** Wem die Bahn gilt: den Noten der gewählten Stimme und dem, was gewählt ist. */
  function bahnEigen() {
    const zeile = rolle.ansicht() === 'trommel' ? rolle.zeileVon(q?.trackId) : null;
    return (daten, o) => daten[o + 6] === ART_GEWAEHLT || (daten[o + 6] !== ART_GEIST && (zeile === null || daten[o + 5] === zeile));
  }
  /** Die Bahnnote unter `x`, aus dem letzten Bild. */
  const bahnTreffer = x => (bahnBild ? saeulenTreffer(bahnBild, x, bahnEigen(), window.devicePixelRatio || 1) : null);
  function setzeMarken() {
    const s = rolle.sicht();
    const lage = (e, tick, an) => {
      const x = s && Number.isFinite(tick) ? xAusTick(s, ppq(), tick) : NaN;
      const sichtbar = an && x >= 0 && x <= s.breite;
      if (e.hidden === sichtbar) e.hidden = !sichtbar;
      if (sichtbar) { const t = `translateX(${(TASTE_PX + x).toFixed(1)}px)`; if (e.style.transform !== t) e.style.transform = t; }
    };
    lage(einsetzMarke, einsetzTick, !!q);
    const start = startSchritt === null ? NaN : startSchritt * ppq() / 4;
    lage(startMarke, start, startSchritt !== null && start < laenge());
    lage(startLinie, start, startSchritt !== null && start < laenge());
    klammer?.zeichne();
  }

  // ── Schreiben ──
  /**
   * Der Wirt sperrt das Studio, solange er schreibt (`inert`), und der Fokus fällt dabei auf `body`. Ein Klick
   * woandershin ist kein solcher Fall.
   */
  for (const ziel of [flaeche, bahn, chance.bahn]) {
    ziel.addEventListener('focusout', e => {
      if (e.relatedTarget || !ziel.closest('[inert]')) return;
      const versuche = (n = 0) => {
        if (document.activeElement && document.activeElement !== document.body) return;
        if (ziel.closest('[inert]')) { if (n < 240) requestAnimationFrame(() => versuche(n + 1)); return; }
        ziel.focus({preventScroll: true});
      };
      requestAnimationFrame(() => versuche());
    });
  }
  async function schreibe(a, text = '') {
    if (!q || gesperrt || (!a?.weg?.length && !a?.setzen?.length)) return;
    zeile = null;
    noten = wendeAn(noten, a); notenStand++;
    rolle.neuZeichnen('quelle');
    if (text) sendeStand(text);
    if (aendernTeil) {
      try { await aendernTeil(a); }
      catch (e) { fehler = e.status === 409 ? 'conflict' : 'error'; aktualisiere(); sendeStand(`${e.message}`); }
      return;
    }
    gesperrt = true; pending = true; fehler = null; entwurf = true; aktualisiere();
    try {
      const gelesen = await aendern(rolleMitAenderung(q, noten, zaehler), q);
      pending = false; gesperrt = false; entwurf = false; quelleWartet = null; quelleSetzen(gelesen, true);
      if (text) sendeStand(`${text} · ${grundText()}`);
    } catch (e) {
      // Der Entwurf bleibt sichtbar; ein Konflikt überschreibt keinen fremden Stand.
      pending = false; fehler = e.status === 409 ? 'conflict' : 'error';
      auswahlStand = ''; aktualisiere(); sendeStand(`${e.message} · Entwurf erhalten. Projekt erneut laden.`);
    }
  }
  async function fahreVerlauf(tat) {
    if (gesperrt || geste) return;
    gesperrt = true; pending = true; fehler = null; aktualisiere();
    try {
      const gelesen = await verlauf(tat);
      pending = false; gesperrt = false; quelleSetzen(gelesen, true);
      sendeStand(tat === 'rueckgaengig' ? 'Zurückgenommen' : 'Wiederholt');
    }
    catch (e) { pending = false; gesperrt = false; fehler = e.status === 409 ? 'conflict' : 'error'; aktualisiere(); sendeStand(e.message); }
  }
  function entferneAuswahl() {
    const ids = gewaehlt().map(n => n.id);
    if (ids.length) void schreibe({weg: ids, setzen: []}, `${ids.length === 1 ? 'Note' : `${ids.length} Noten`} entfernt`);
  }
  function feldAendern(name, input) {
    const auswahl = gewaehlt();
    const eingabe = leseEingabe(input.value);
    if (!eingabe) {
      if (input.value.trim()) sendeStand('Eine Zahl eingeben oder relativ wie +3 oder -2');
      auswahlStand = ''; aktualisiere(); return;
    }
    const setzen = feldSetzen(auswahl, name, eingabe, {ppq: ppq(), laengeTicks: laenge(), singt: n => rolle.silbe(n)});
    auswahlStand = '';
    if (setzen.length) void schreibe({weg: [], setzen}, `${FELDER.find(f => f.name === name).text} geändert`);
    else aktualisiere();
  }
  /** Eine Note aus einer anderen Spur: Sie spielt wie die Zielspur, und in einer Trommelzeile auf deren Schlagton. */
  function alsZielspur(n) {
    const klang = q.spuren?.find(s => s.id === q.trackId)?.content?.instrument ?? {};
    const ton = Number.isInteger(klang.rootNote) ? klang.rootNote : TROMMEL_TON;
    return {...n, mode: klang.noteMode === 'oneShot' ? 'oneShot' : 'gate', ...(rolle.ansicht() === 'trommel' ? {pitch: ton} : {})};
  }
  function befehl(name, tick = einsetzTick) {
    if (gesperrt || geste || !q) return;
    if (name === 'rueckgaengig' || name === 'wiederholen') { void fahreVerlauf(name); return; }
    if (name === 'alles') { const ids = eigene().map(n => n.id); rolle.setzeAuswahl(ids); sendeStand(`${ids.length} Noten gewählt`); return; }
    if (name === 'kopieren' || name === 'duplizieren') {
      const auswahl = gewaehlt();
      if (!auswahl.length) return;
      ablage = ablageAus(auswahl);
      if (name === 'kopieren') { aktualisiere(); sendeStand(`${auswahl.length} Noten kopiert`); return; }
      tick = doppelStelle(auswahl, rolle.rasterTicks(), ppq());
    }
    if (name === 'einfuegen' || name === 'duplizieren') {
      if (!ablage?.noten.length) { sendeStand('Zwischenablage leer – Noten wählen und kopieren.'); return; }
      // Trommelansicht mit allen Zeilen der Ablage: jede Note bleibt in ihrer. Sonst landet alles in der bearbeiteten Spur.
      const zeilen = rolle.ansicht() === 'trommel' && ablage.noten.every(n => rolle.spuren().includes(n.trackId));
      const setzen = einfuegen(ablage, tick, {kennung, spurId: zeilen ? null : q.trackId, laengeTicks: laenge()})
        ?.map((n, i) => (zeilen || ablage.noten[i].trackId === q.trackId ? n : alsZielspur(n)));
      if (!setzen) {
        sendeStand(name === 'duplizieren' ? 'Hinter der Auswahl ist nicht genug Platz – Muster verlängern.'
          : 'Für diese Kopie ist hinter der Einfügemarke nicht genug Platz – Einfügemarke nach vorn setzen oder Muster verlängern.');
        return;
      }
      void schreibe({weg: [], setzen}, `${setzen.length} Noten eingefügt`);
      rolle.setzeAuswahl(setzen.map(n => n.id), setzen[0].id);
    }
  }

  // ── Anschlagbahn: heben, malen und Tasten ──
  let bahnDruck = null;
  const anschlagWert = v => Math.max(1, Math.min(127, Math.round(v)));
  /** Eine Zeigerstelle als Zeit und Anschlag: Der Kopf der Säule steht dann genau unter dem Zeiger. */
  const bahnStelle = (rand, e) => ({tick: tickAusX(rolle.sicht(), ppq(), e.clientX - rand.left),
    wert: anschlagWert((rand.bottom - e.clientY) / bahnRaum(rand.height) * 127)});
  /** Ab hier malt der Zug: Die Auswahl steht wieder wie vor dem Druck und grenzt ihn ein, wenn er in ihr ansetzt. */
  function beginneStrich(z) {
    const px = pxJeTick(rolle.sicht(), ppq());
    rolle.setzeAuswahl(z.vorher, z.vorherAnker);
    z.heben = null;
    z.strich = {noten: strichNoten(eigene().filter(n => n.trackId === q.trackId), gewaehlt(), z.stelle.tick, 24 / px),
      breit: 8 / px, letzte: z.stelle, werte: new Map(), gerade: false};
  }
  /** Der Strich folgt dem Zeiger; mit Umschalt gilt nur noch die Gerade vom Ansatz bis zur Hand. */
  function streiche(z, e) {
    const s = z.strich, stelle = bahnStelle(z.rand, e);
    s.gerade = !!e.shiftKey;
    if (s.gerade) s.werte = streicheAnschlag(s.noten, z.stelle, stelle, s.breit);
    else streicheAnschlag(s.noten, s.letzte, stelle, s.breit, s.werte);
    s.letzte = stelle; z.x = e.clientX;
  }
  const hub = z => z.stelle.wert - Math.round(z.dy / bahnRaum(z.rand.height) * 127);
  const bahnAenderung = z => ({weg: [], setzen: z.strich ? anschlag(z.strich.noten, {werte: z.strich.werte})
    : anschlag(z.heben.noten, {d: hub(z) - z.heben.basis})});
  /** Das Ergebnis im Bild und an der Hand: große Zahl, daneben, was der Zug gerade tut. */
  function zeigeBahn(z) {
    rolle.vorschau(bahnAenderung(z));
    const anzahl = z.heben?.noten.length;
    rolle.hand(String(z.strich ? z.strich.letzte.wert : anschlagWert(hub(z))),
      z.strich ? (z.strich.gerade ? 'Gerade' : 'Kurve') : anzahl > 1 ? `${anzahl} Noten` : 'Anschlag',
      z.x, flaeche.getBoundingClientRect().bottom);
  }
  bahn.addEventListener('pointerdown', e => { bahnDruck = e.button === 0 && !gesperrt && q ? e : null; }, true);
  ziehe(bahn, {
    aktiv: () => !gesperrt && !!q && !geste, einheit: 1, schwelle: 2,
    lies() {
      const e = bahnDruck; bahnDruck = null; if (!e || !rolle.sicht()) return null;
      const rand = bahn.getBoundingClientRect();
      const id = bahnTreffer(e.clientX - rand.left), n = id && rolle.note(id);
      const z = {rand, stelle: bahnStelle(rand, e), vorher: rolle.auswahl(), vorherAnker: rolle.anker(), dy: 0, x: e.clientX,
        heben: null, strich: null};
      if (n) {
        if (!rolle.auswahlMenge().has(id)) rolle.setzeAuswahl([id], id);
        z.heben = {noten: gewaehlt(), basis: n.velocity};
      } else {
        beginneStrich(z);
        if (!z.strich.noten.length) return null;
      }
      geste = true; zeigeBahn(z); aktualisiere();
      return z;
    },
    bewege(z, dx, dy, e) {
      z.dy = dy;
      // Auf einer Säule hebt der Zug; wer deutlich quer zieht, malt, und zwar ab dem Druckpunkt.
      if (!z.strich && Math.abs(dx) > 10 && Math.abs(dx) > Math.abs(dy)) beginneStrich(z);
      if (z.strich) streiche(z, e);
      return z;
    },
    vorschau(z, laeuft, info) {
      if (info?.abgebrochen) { geste = false; rolle.hand(); rolle.vorschau(null); rolle.setzeAuswahl(z.vorher, z.vorherAnker); aktualisiere(); return; }
      zeigeBahn(z);
    },
    ablegen(z) {
      geste = false; rolle.hand(); rolle.vorschau(null);
      void schreibe(bahnAenderung(z), 'Anschlag geändert');
      bahn.focus({preventScroll: true});
    },
  });
  bahn.addEventListener('keydown', e => {
    const delta = {ArrowUp: 1, ArrowDown: -1, PageUp: 10, PageDown: -10}[e.key];
    if (!delta && e.key !== 'Home' && e.key !== 'End') return;
    e.preventDefault(); e.stopImmediatePropagation();
    if (gesperrt || geste) return;
    const auswahl = gewaehlt();
    if (!auswahl.length) { sendeStand('Keine Note gewählt – in der Rolle eine Note wählen.'); return; }
    const setzen = anschlag(auswahl, e.key === 'Home' ? {wert: 1} : e.key === 'End' ? {wert: 127} : {d: delta});
    void schreibe({weg: [], setzen}, 'Anschlag geändert');
  }, true);

  // ── Startpunkt
  anfang.addEventListener('click', () => {
    const fokus = document.activeElement === anfang;
    startpunktSetzen(null);
    if (fokus) rolle.fokus();
  });
  /** Nur bei Änderung: Der Editor reicht den Startpunkt in jedem Bild, wie den Abspielkopf. */
  let startStand = '';
  function zeichneStart() {
    if (`${startSchritt}` === startStand) return;
    startStand = `${startSchritt}`;
    anfang.hidden = startSchritt === null;
    anfang.setAttribute('aria-label', startSchritt === null ? 'Startpunkt am Anfang'
      : `Startpunkt Takt ${seqStartpunktText(startSchritt)} – zurück an den Anfang`);
    setzeMarken();
  }

  /** Farben neu lesen: nach einem Spurwechsel. */
  function farbeNeu() { bahnFarben = null; rolle.neuZeichnen('farbe'); }

  /** Bis wann eine Zeile, die von außen auf die Spur kommt, ganz ins Bild rückt. */
  let zeileBis = 0;
  const zeileInsBild = () => { if (!geste && rolle.ansicht() !== 'trommel' && eigene().length) rolle.oeffnen(); };
  function wartendeQuelle(auchVerborgen = false) {
    if (quelleWartet && !gesperrt && !geste) { const w = quelleWartet; quelleWartet = null; quelleSetzen(w, false, auchVerborgen); }
  }
  /** Hinter einem anderen Reiter merkt sich die Rolle nur, was gilt, und liest es, sobald man sie sieht. */
  function quelleSetzen(neu, erzwingen = false, auchVerborgen = false) {
    if (!neu) return;
    if (geste || (pending && !erzwingen) || (gesperrt && entwurf && !erzwingen) || (!erzwingen && !auchVerborgen && istVerborgen(host))) { quelleWartet = neu; return; }
    quelleWartet = null;
    const key = `${neu.projekt}:${neu.muster.id}:${neu.trackId}`;
    // Die Signatur ist die Revision des Projekts, nicht ein Abdruck der Notenliste.
    const sig = `${neu.revision}:${neu.editRevision ?? ''}:${neu.trackId}:${neu.muster.length?.tick}:${neu.muster.notes.length}`;
    if (!erzwingen && key === adresse && sig === signatur) return;
    const musterWechsel = q?.projekt !== neu.projekt || q?.muster.id !== neu.muster.id;
    const spurWechsel = key !== adresse;
    // Kopiert bleibt kopiert, über Spuren und Muster hinweg; ein anderes Projekt hat andere Zeiten und Spuren.
    if (q && (q.projekt !== neu.projekt || q.adresse !== neu.adresse)) ablage = null;
    q = neu; noten = neu.muster.notes; notenStand++;
    zeichneSpurspalte(neu);
    spurenGeraet = (neu.spuren ?? []).map(s => { const g = geraetVon(s); return g ? {...s, geraet: {...g, familie: familieVon(s)}} : s; });
    const vorgabe = typeof zeilenVorgabe === 'function' ? zeilenVorgabe(neu) : zeilenVorgabe;
    zeilenListe = vorgabe?.length ? vorgabe : trommelZeilen(neu.spuren, neu.trackId);
    gesperrt = false; pending = false; fehler = null; entwurf = false; signatur = sig;
    zaehler = spurWechsel ? (neu.rolle?.zaehler ?? 0) : Math.max(zaehler, neu.rolle?.zaehler ?? 0);
    // Die Ansicht folgt der Spur: Trommelspuren öffnen in der Trommelansicht, solange niemand anders gewählt hat.
    const sollAnsicht = zeilenListe ? (ansichtWahl ?? 'trommel') : 'ton';
    if (sollAnsicht !== rolle.ansicht()) rolle.setzeAnsicht(sollAnsicht);
    else rolle.neuZeichnen('quelle');
    if (spurWechsel) {
      einsetzTick = 0; dauerTicks = 0;
      rolle.setzeAuswahl([]);
      // Die Noten in der Farbe der Spur, dieselbe Quelle wie die Rackzeile; Zeichner und Bahn lesen neu.
      const farbe = spurFarbeVon(neu.spuren, neu.trackId) || 'var(--signal)';
      host.style.setProperty('--rolle-spurfarbe', farbe); chance.farbe(farbe);
      farbeNeu();
      // Die Rolle öffnet auf der Linie: senkrecht auf die Töne der Spur eingepasst, waagerecht bleibt der Zoom.
      if (musterWechsel) rolle.oeffnen();
      else if (rolle.ansicht() !== 'trommel') rolle.tonEinpassen();
    }
    adresse = key; auswahlStand = '';
    const kommt = performance.now() < zeileBis;
    if (zeile) { const da = eigene().map(n => n.id).join(); if (kommt) zeile.noten = da; else if (zeile.noten !== da) zeile = null; }
    zeigeFahrten(); fahrtFeld?.projekt(neu.trackId); tonartStellen(); klangbild.binde();
    aktualisiere();
    if (kommt) zeileInsBild();
  }

  aktualisiere();
  sichtVon(host, host, ja => { if (ja) wartendeQuelle(); });
  return {
    quelle: (neu, erzwingen = false) => quelleSetzen(neu, erzwingen),
    zeichneStatus: zeichneFeedback,
    sperren(text) { gesperrt = true; auswahlStand = ''; aktualisiere(); sendeStand(text); },
    bereichZeigen(bereich) {
      wartendeQuelle(true);
      if (!q || geste || pending) return false;
      const t0 = tickVon(bereich.start), t1 = tickVon(bereich.end);
      if (!(t0 >= 0) || !(t1 > t0) || t1 > laenge()) return false;
      const ids = rahmenIds(rolle.index(), rolle.spuren(), t0, t1, 0, 127);
      const erste = ids.length ? rolle.note(ids[0]) : null;
      rolle.zeigeBereich(t0, t1, erste?.pitch ?? null);
      rolle.setzeAuswahl(ids, ids[0]);
      return true;
    },
    /** Kokytos hat eine gesungene Zeile gelegt: Sie steht ganz im Bild, jetzt und in der Fassung, die gleich nachkommt, und `satz` in der
     * Leiste darüber; mit `warnt` in der Farbe dessen, was misslang. */
    zeileZeigen(satz = '', warnt = false) {
      zeileBis = performance.now() + 1500; zeile = satz ? {satz, warnt, noten: eigene().map(n => n.id).join()} : null;
      zeileInsBild(); auswahlStand = ''; aktualisiere();
    },
    auswaehlen(ids) {
      wartendeQuelle(true);
      if (!q || geste || pending) return;
      const eigen = new Set(eigene().map(n => n.id));
      const gewaehltIds = ids.filter(id => eigen.has(id));
      rolle.setzeAuswahl(gewaehltIds, gewaehltIds[0]);
    },
    /** Die Zeichenschleife des Studios ruft das in jedem Bild; die Rolle zeichnet selbst nur bei Änderung. */
    zeichne() { zeichneFeedback(); },
    /** `runde`: die wievielte Runde dieses Musters läuft (ab 0), `null` = unbekannt. */
    abspielkopf(schritt, runde = null) {
      const tick = Number.isFinite(schritt) && schritt >= 0 ? schritt * ppq() / 4 : null;
      // Hinter einem anderen Reiter bewegt sich hier nichts; das nächste Bild nach dem Zeigen stellt alles.
      if (istVerborgen(host)) { rolle.abspielkopf(tick); return; }
      chance.kopf(tick, runde); rolle.abspielkopf(tick);
      // Mitlaufen: nur außerhalb einer Geste, und den Schalter erst fragen, wenn umgeblättert würde.
      if (tick !== null && !geste && tick < laenge()) {
        const s = rolle.sicht(), x = s ? xAusTick(s, ppq(), tick) : 0;
        if (s && (x < 0 || x > s.breite - Math.min(24, s.breite / 4)) && mitlaufen()) rolle.zeigeTick(tick);
      }
    },
    /** Der Startpunkt des gezeigten Musters in Sechzehnteln, `null` = am Anfang. */
    startpunkt(schritt) { startSchritt = Number.isFinite(schritt) && schritt >= 0 ? schritt : null; zeichneStart(); },
    /** Was in diesem Muster kreist: `{von, bis, klingt}` in Sechzehnteln, sonst `null`. */
    kreis(stand) { klammer?.zeige(stand); },
    /** Was gewählt ist; steht schon ein anderes Muster oder eine andere Spur an, nichts mehr. */
    auswahl: () => (quelleWartet && (quelleWartet.muster.id !== q?.muster.id || quelleWartet.trackId !== q?.trackId) ? [] : rolle.auswahl()),
    /** Strg + A von irgendwo im Studio: alle Töne der gezeigten Spur, solange die Rolle zu sehen ist. Der Fokus geht mit, damit Entf,
     * Pfeile und Strg + C danach diese Töne meinen. */
    allesWaehlen() {
      if (!q || istVerborgen(host) || host.getClientRects?.().length === 0) return false;
      befehl('alles'); rolle.fokus();
      return true;
    },
    /** Entf von außerhalb der Rolle, nach einem Knopfdreh: nimmt die gewählten Noten, solange die Rolle zu sehen ist. */
    auswahlEntfernen() {
      if (!q || istVerborgen(host) || host.getClientRects?.().length === 0 || !gewaehlt().length) return false;
      if (!gesperrt && !geste) entferneAuswahl();
      return true;
    },
    zustand: () => ({geste, pending, entwurf, status: feedback()}),
    /** Für Proben: die Rolle und ihre Gesten. */
    rolle, gesten, lineal: LINEAL_PX,
  };
}
