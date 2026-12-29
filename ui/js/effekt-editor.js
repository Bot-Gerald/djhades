import { ziehe } from './ziehen.js';
import { liveZug } from './live-zug.js';
import { FX_BILD, effekteVonSpur, effektName, effektParameter, effektParameterSetzen, effektParameterVollstaendig, effektWertGrenzhinweis, rootAudioTrackIds, spurMehrfachGenutzt, sidechainQuellen, effektRezepte, effektRezeptTat, bewegungArtName } from './schnitt-fx-modell.js';
import { baueFilterBild, baueTakttor } from './effekt-bild.js';
import { fxAus, fxKennung, fxParam } from './effekt-fahrt.js';
import { fahrtBahn, fahrtWertBei } from './geraet-fahrtwert.js';
import { baueSpurbild } from './spureffekt-griff.js';
import { mitSpureffekten, spureffekt, spurWerte } from './spureffekte.js';
import { symbol } from './symbole.js';
import { verlaufWunsch } from './tastenrecht.js';
import { baueVokalFolge } from './vokal-folge.js';
import { adresseVonSpur } from './geraet-regler.js';
import { bpmVon } from './seq-mixer-modell.js';

const ALLE_ARTEN = mitSpureffekten(['echo', 'hall', 'filter', 'saturation', 'compressor', 'distortionChain', 'movement', 'gate']);
const typWort = effektName;
const prozent = (wert) => `${Math.round(Number(wert) * 100)} %`;

/** Das Tempo, mit dem die Engine die Effekte dieser Spur rechnet. `eigen` nennt es, wo kein Projekt eins trägt (Deck); eine
 * Sequenzerspur läuft im Tempo ihres Sequenzers, eine Audiospur im ersten Tempo der Tempokarte. */
export function effektTempo(dokument, spurId, eigen = null) {
  if (Number(eigen) > 0) return Number(eigen);
  const seq = adresseVonSpur(dokument, spurId), karte = Number(dokument?.tempo?.[0]?.bpm);
  return !seq && karte > 0 ? karte : bpmVon(dokument, seq?.seqDeck ?? 'global');
}

/** Baut den Effektzugang im Clip- und Spurinspektor und den schwebenden Editor. */
export function ruesteEffektEditor({ clipAnsicht, spurAnsicht, zustand, melde: meldeStand, sperrSatz,
  projektStand, leseStand: leseSchnittEffektStand, sendeTat: sendeSchnittEffektTat,
  wahl: wahlAdapter = null, spurIds = rootAudioTrackIds, kennung = 'schnitt', mitVerlauf = false, mitSidechain = false,
  schliessenBeiRevision = true, arten = ALLE_ARTEN, artenGrund = '', torquellen = null, lage = null,
  live = null, sendeLive = null, tempo = null }) {
  const bpm = () => effektTempo(stand?.dokument, spurId, tempo?.());
  // `live` und `sendeLive`: Ein Adapter, der sie nennt, hört jeden Wertregler im Zug — `live` baut aus Effekt, Feld
  // und Wert einen leichten Befehl (`effektParam`), `sendeLive` schickt ihn. Behalten wird beim Loslassen über
  // `sendeTat` als Werttat: Sie sperrt keinen Regler, baut ihn nicht neu, und ein zweiter Wert während der Übernahme
  // wartet, statt verworfen zu werden.
  const tueren = [];
  let sicht = { art: 'projekt', spur: null, wort: '', projekt: null, revision: null };
  let stand = null;
  let spurId = null;
  let spurIndex = null;
  let effektId = null;
  let besitz = 0;
  let busy = false;
  let dialogOeffner = null;
  let fenster = { x: 0, y: 0 };
  let intentEpoch = 0;
  const nachgereicht = new Map();

  const element = (tag, klasse, text = '') => {
    const e = document.createElement(tag);
    if (klasse) e.className = klasse;
    if (text) e.textContent = text;
    return e;
  };
  const knopf = (text, aria, klasse = 'knopf knopf-still knopf-schmal') => {
    const b = element('button', klasse, text);
    b.type = 'button';
    b.setAttribute('aria-label', aria);
    return b;
  };
  const section = (ansicht, kennung) => {
    if (!ansicht) return;
    const tuere = element('section', 'schnitt-fx-tuer');
    tuere.setAttribute('aria-label', 'Effekte der Audiospur');
    const kopf = element('h3', 'insp-gruppe', 'Effekte');
    const auf = knopf('Öffnen', 'Effekte dieser Audiospur öffnen');
    const hinweis = element('p', 'schnitt-fx-tuer-hinweis', 'Die Effektkette gehört zur Audiospur.');
    hinweis.setAttribute('role', 'status');
    auf.addEventListener('click', () => { void oeffne(kennung, auf); });
    tuere.append(kopf, auf, hinweis);
    ansicht.append(tuere);
    tueren.push({ kennung, tuere, auf, hinweis });
  };

  const panel = element('section', 'schnitt-fx-editor');
  panel.hidden = true;
  panel.setAttribute('role', 'dialog');
  panel.setAttribute('aria-modal', 'false');
  panel.setAttribute('aria-labelledby', `${kennung}-fx-titel`);
  panel.setAttribute('aria-describedby', `${kennung}-fx-hilfe ${kennung}-fx-stand`);
  panel.tabIndex = -1;

  const kopf = element('header', 'schnitt-fx-kopf');
  const ziehgriff = element('div', 'schnitt-fx-ziehgriff');
  ziehgriff.tabIndex = 0;
  ziehgriff.setAttribute('role', 'group');
  ziehgriff.setAttribute('aria-label', 'Effektfenster verschieben · Pfeiltasten bewegen es');
  ziehgriff.draggable = false;
  ziehgriff.addEventListener('dragstart', (e) => e.preventDefault());
  ziehgriff.addEventListener('contextmenu', (e) => e.preventDefault());
  const titel = element('h2', 'schnitt-fx-titel', 'Effekte');
  titel.id = `${kennung}-fx-titel`;
  const schliessen = knopf('Schließen', 'Effektfenster schließen, Escape');
  schliessen.addEventListener('click', () => schliesse());
  ziehgriff.append(titel);
  kopf.append(ziehgriff, schliessen);

  const quelle = element('p', 'schnitt-fx-quelle');
  const alleArten = arten.length === ALLE_ARTEN.length;
  const artenWorte = arten.map((a) => effektName(a));
  const artenSatz = artenWorte.length > 1 ? `${artenWorte.slice(0, -1).join(', ')} oder ${artenWorte.at(-1)}` : (artenWorte[0] ?? '');
  const leerSatz = `Noch keine Effekte. ${artenSatz} hinzufügen.`;
  const hilfe = element('p', 'schnitt-fx-hilfe', alleArten
    ? 'Effekte wirken in der angezeigten Reihenfolge. Filter formen den Klang, Sättigung fügt Obertöne hinzu, der Kompressor gleicht Pegelspitzen aus und der Verzerrer zerrt nur über dem Bass. Bewegung macht breit und lässt schweben, das Takttor macht aus einem langen Klang einen Rhythmus.'
    : `Effekte wirken in der angezeigten Reihenfolge.${artenGrund ? ` ${artenGrund}` : ''}`);
  hilfe.id = `${kennung}-fx-hilfe`;
  // Deck und Spur nennen ihren Signalweg beim Öffnen; ohne ihn steht hier nichts.
  if (wahlAdapter) { hilfe.textContent = ''; hilfe.hidden = true; }
  const status = element('p', 'schnitt-fx-stand');
  status.id = `${kennung}-fx-stand`;
  status.setAttribute('role', 'status');
  status.setAttribute('aria-live', 'polite');
  const verlauf = element('div','schnitt-fx-hinzufuegen');
  const zurueck = knopf('Rückgängig','Letzte Effektänderung rückgängig machen');
  const wieder = knopf('Wiederholen','Effektänderung wiederholen');
  zurueck.addEventListener('click',()=>{void tat({tat:'rueckgaengig',spurId},'Änderung rückgängig gemacht');});
  wieder.addEventListener('click',()=>{void tat({tat:'wiederholen',spurId},'Änderung wiederholt');});
  if(mitVerlauf) verlauf.append(zurueck,wieder);
  const listeKopf = element('h3', 'insp-gruppe', 'Reihenfolge der Effekte');
  const liste = element('ol', 'schnitt-fx-liste');
  liste.setAttribute('aria-label', 'Effekte in Abspielreihenfolge');
  const hinzufuegen = element('div', 'schnitt-fx-hinzufuegen schnitt-fx-setzen');
  // Je Art ein Knopf; eine neue Art braucht hier keine Zeile.
  const anlegen = new Map(arten.map((art) => {
    const b = knopf('', `${effektName(art)} an diese Audiospur anhängen`, 'schnitt-fx-setze');
    b.append(symbol(FX_BILD[art] ?? 'fx', 14), element('span', '', effektName(art))); b.title = `${effektName(art)} anhängen`;
    b.addEventListener('click', () => { void tat({ tat: 'effektAnlegen', spurId, art }, `${effektName(art)} hinzugefügt`); });
    return [art, b];
  }));
  hinzufuegen.append(...anlegen.values());
  const reglerTitel = element('h3', 'insp-gruppe', 'Gewählter Effekt');
  const regler = element('div', 'schnitt-fx-regler');
  const schalter = element('div', 'schnitt-fx-schalter');
  const aktiv = element('label', 'insp-schalter');
  const aktivText = element('span', '', 'Eingeschaltet');
  const aktivFeld = document.createElement('input');
  aktivFeld.type = 'checkbox';
  aktivFeld.setAttribute('role', 'switch');
  aktivFeld.setAttribute('aria-label', 'Effekt einschalten');
  aktiv.append(aktivText, aktivFeld);
  const umgangen = element('label', 'insp-schalter');
  const umgangenText = element('span', '', 'Umgangen');
  const umgangenFeld = document.createElement('input');
  umgangenFeld.type = 'checkbox';
  umgangenFeld.setAttribute('role', 'switch');
  umgangenFeld.setAttribute('aria-label', 'Effekt umgehen');
  umgangen.append(umgangenText, umgangenFeld);
  schalter.append(aktiv, umgangen);
  panel.append(kopf, quelle, hilfe, status, ...(mitVerlauf?[verlauf]:[]), listeKopf, liste, hinzufuegen, reglerTitel, schalter, regler);
  document.body.append(panel);
  // Fokus nur zurueckholen, wenn waehrend der Anfrage keine neue Auswahl einging.
  document.addEventListener('pointerdown', () => { if (!panel.hidden) intentEpoch += 1; }, true);
  document.addEventListener('focusin', (e) => {
    if (!panel.hidden && e.target !== panel && e.target !== document.body && e.target !== document.documentElement) intentEpoch += 1;
  }, true);

  ziehe(ziehgriff, {
    schwelle: 4,
    schritt: 16,
    fein: 4,
    aktiv: () => !panel.hidden,
    lies: () => ({ ...fenster }),
    bewege: (start, dx, dy) => ({ x: start.x + dx, y: start.y + dy }),
    vorschau: (pos) => setzeFenster(pos),
    ablegen: (pos) => { fenster = begrenzeFenster(pos); setzeFenster(fenster); },
  });

  function begrenzeFenster(pos) {
    const r = panel.getBoundingClientRect();
    const rand = 12;
    return {
      x: Math.min(Math.max(rand, pos.x), Math.max(rand, window.innerWidth - Math.min(r.width, window.innerWidth) - rand)),
      y: Math.min(Math.max(rand, pos.y), Math.max(rand, window.innerHeight - Math.min(r.height, window.innerHeight) - rand)),
    };
  }
  function setzeFenster(pos) {
    fenster = begrenzeFenster(pos);
    panel.style.left = `${fenster.x}px`;
    panel.style.top = `${fenster.y}px`;
  }
  /** Der Zählsatz steht nur für Vorleser da: Die Liste darunter zeigt dasselbe. Leere Kette und Meldungen sieht jeder. */
  function zeigeZahl(n) {
    status.textContent = n ? `${n} ${n === 1 ? 'Effekt' : 'Effekte'} in der Kette.` : leerSatz;
    status.classList.toggle('visuell-versteckt', n > 0);
  }
  /**
   * Der gewöhnliche Ablauf einer Tat: Nur der Text wechselt, die Sichtbarkeit nie. Die Zeile steht über den Reglern; erschiene
   * sie beim Loslassen, rutschten sie unter der Hand weg.
   */
  function ablauf(text) { status.textContent = text; }
  /** Eine Meldung: für alle zu sehen. */
  function sage(text) {
    status.textContent = text;
    status.classList.remove('visuell-versteckt');
  }
  function melde(text) {
    sage(text);
    if (typeof meldeStand === 'function') meldeStand(text);
  }
  // Die Tueren haengen auch an `busy`.
  function tuerenStellen() {
    const sperre = sicht.spur === null ? null : sperrSatz?.(sicht.spur);
    for (const tuer of tueren) {
      const passend = tuer.kennung === 'spur' ? sicht.art === 'spur' : (sicht.art === 'clip' || sicht.art === 'clips');
      tuer.auf.disabled = !passend || sicht.spur === null || Boolean(sperre) || busy;
    }
  }
  function gesperrt(an) {
    busy = an;
    tuerenStellen();
    zurueck.disabled=an||!(stand?.verlauf?.rueckgaengig>0);
    wieder.disabled=an||!(stand?.verlauf?.wiederholen>0);
    const effekt = effektAktuell();
    const bearbeitbar = Boolean(effekt && effektParameterVollstaendig(effekt));
    for (const b of anlegen.values()) b.disabled = an || !stand;
    aktivFeld.disabled = an || !bearbeitbar;
    umgangenFeld.disabled = an || !bearbeitbar;
    for (const b of panel.querySelectorAll('.schnitt-fx-zeile button, .schnitt-fx-regler input, .schnitt-fx-regler select')) {
      const parameterfeld = b.classList.contains('schnitt-fx-parameter-control');
      b.disabled = an || !stand || (parameterfeld && !bearbeitbar) || b.dataset.randGesperrt === 'true';
    }
  }
  function veralteteSicht(text) {
    stand = null;
    spurId = null;
    effektId = null;
    bildWeg();
    liste.replaceChildren();
    regler.replaceChildren();
    aktivFeld.checked = false;
    umgangenFeld.checked = false;
    gesperrt(false);
    sage(text);
  }

  function effektAktuell() {
    return stand && effekteVonSpur(stand.dokument, spurId).find((e) => e.id === effektId) || null;
  }

  function zeigeListe() {
    const effekte = stand ? effekteVonSpur(stand.dokument, spurId) : [];
    const kinder = effekte.map((e, i) => {
      const zeile = element('li', 'schnitt-fx-zeile');
      zeile.dataset.effektId = e.id;
      if (e.id === effektId) zeile.dataset.gewaehlt = 'true';
      const beschreibung = effektParameter(e.kind);
      const waehlen = knopf(typWort(e.kind), `${typWort(e.kind)} ${beschreibung ? 'bearbeiten' : 'anzeigen'} · Position ${i + 1}`, 'schnitt-fx-auswahl');
      waehlen.setAttribute('aria-pressed', String(e.id === effektId));
      waehlen.addEventListener('click', () => { effektId = e.id; zeichne(); panel.querySelector('.schnitt-fx-parameter-control')?.focus(); });
      const zustand = element('span', 'schnitt-fx-zustand', e.enabled === false ? 'Aus' : (e.bypassed === true ? 'Umgangen' : 'Aktiv'));
      const hoch = knopf('↑', `${typWort(e.kind)} nach oben`, 'schnitt-fx-kurz');
      hoch.dataset.randGesperrt = String(i === 0);
      hoch.addEventListener('click', () => { void tat({ tat: 'effektVerschieben', spurId, effektId: e.id, platz: i }, 'Effekt nach oben verschoben'); });
      const runter = knopf('↓', `${typWort(e.kind)} nach unten`, 'schnitt-fx-kurz');
      runter.dataset.randGesperrt = String(i === effekte.length - 1);
      runter.addEventListener('click', () => { void tat({ tat: 'effektVerschieben', spurId, effektId: e.id, platz: i + 2 }, 'Effekt nach unten verschoben'); });
      const weg = knopf('', `${typWort(e.kind)} entfernen`, 'schnitt-fx-kurz');
      weg.append(symbol('x', 12)); weg.title = 'Entfernen';
      weg.disabled = busy || !stand;
      weg.addEventListener('click', () => { void tat({ tat: 'effektEntfernen', spurId, effektId: e.id }, `${typWort(e.kind)} entfernt`); });
      zeile.append(waehlen, zustand, hoch, runter, weg);
      return zeile;
    });
    liste.replaceChildren(...kinder);
    if (!effekte.length && stand) {
      const leer = element('li', 'schnitt-fx-leer', leerSatz);
      liste.append(leer);
    }
  }

  function wertDes(effekt, beschreibung) {
    return beschreibung.objekt === 'parameters'
      ? spurWerte(effekt)[beschreibung.feld]
      : effekt[beschreibung.feld];
  }

  function feldFuer(effekt, beschreibung) {
    const zeile = element('label', 'schnitt-fx-parameter');
    const kopf = element('span', 'schnitt-fx-parameter-wort', beschreibung.wort);
    const bisher = wertDes(effekt, beschreibung);
    // Stufen im Takt sind eine Wahl mit Zahlen, ein Schalter trägt 0 und 1; Frequenzen und Zeiten der Spureffekte
    // stehen in Oktaven auf dem Schieber.
    const schalter = beschreibung.typ === 'schalter', log = beschreibung.log === true;
    let regler;
    let wert = null;
    let wurf = null;
    if (beschreibung.typ === 'auswahl') {
      regler = document.createElement('select');
      for (const option of beschreibung.optionen) {
        const eintrag = element('option', '', option.wort);
        eintrag.value = option.wert;
        regler.append(eintrag);
      }
      regler.value = String(bisher ?? '');
      if (beschreibung.folge) {
        // Die Felder im Bild stellen die Wahl nach; was keine der fertigen ist, steht hier als „Eigene“.
        const eigene = element('option', '', 'Eigene');
        zeigeFolge = (folge) => {
          if (beschreibung.optionen.some((o) => o.wert === folge)) eigene.remove();
          else { eigene.value = folge; regler.prepend(eigene); }
          regler.value = folge;
        };
        zeigeFolge(String(bisher ?? ''));
        wurf = knopf('', `${beschreibung.wort} würfeln`);
        wurf.append(symbol('chance', 14));
        wurf.addEventListener('click', () => vokalFolge?.wuerfle());
      }
    } else if (beschreibung.typ === 'stufen') {
      regler = document.createElement('select');
      // „Frei“ gibt es nur, wo ein zweiter Regler die Zeit in Millisekunden stellt.
      const paar = Object.values(spureffekt(effekt.kind)?.paare ?? {}).some((p) => p.takt === beschreibung.feld);
      const stufen = [...(paar ? [[0, 'frei']] : []), ...beschreibung.stufen];
      if (!stufen.some(([w]) => w === bisher)) stufen.push([bisher, `${String(Math.round(bisher * 100) / 100).replace('.', ',')} Schläge`]);
      regler.append(...stufen.map(([w, name]) => { const o = element('option', '', name); o.value = String(w); return o; }));
      regler.value = String(bisher);
    } else if (schalter) {
      regler = document.createElement('input');
      regler.type = 'checkbox';
      regler.setAttribute('role', 'switch');
      regler.checked = bisher >= 0.5;
    } else {
      regler = document.createElement('input');
      regler.type = beschreibung.typ === 'zahl' ? 'number' : 'range';
      regler.min = String(log ? 0 : beschreibung.min);
      regler.max = String(log ? 1000 : beschreibung.max);
      regler.step = String(log ? 1 : beschreibung.schritt);
      wert = element('output', 'schnitt-fx-parameter-wert');
    }
    const liesWert = () => (schalter ? Number(regler.checked) : log
      ? Math.round(beschreibung.min * (beschreibung.max / beschreibung.min) ** (Number(regler.value) / 1000) / beschreibung.schritt) * beschreibung.schritt
      : Number(regler.value));
    const setzeWert = (n) => {
      if (schalter) regler.checked = n >= 0.5;
      else regler.value = String(log ? 1000 * Math.log(n / beschreibung.min) / Math.log(beschreibung.max / beschreibung.min) : n);
      zeigeWert();
    };
    regler.classList.add('schnitt-fx-parameter-control');
    regler.dataset.feld = beschreibung.feld;
    regler.setAttribute('aria-label', `${beschreibung.wort} des Effekts ${typWort(effekt.kind)}`);
    zeile.append(kopf, regler);
    if (wert ?? wurf) zeile.append(wert ?? wurf);
    if (beschreibung.hilfe) {
      const grenzHinweis = effektWertGrenzhinweis(effekt, beschreibung);
      const hilfeText = element('small', 'schnitt-fx-parameter-hilfe', [beschreibung.hilfe, grenzHinweis].filter(Boolean).join(' '));
      const id = `schnitt-fx-param-${effekt.id.replace(/[^a-zA-Z0-9_-]/g, '-')}-${beschreibung.feld}`;
      hilfeText.id = id;
      regler.setAttribute('aria-describedby', id);
      zeile.append(hilfeText);
    }
    const zeigeWert = () => {
      if (!wert) return;
      const n = liesWert();
      const zahl = String(Math.round(n * 100) / 100).replace('.', ',');
      wert.value = beschreibung.schreibe?.(n, (effektAktuell() ?? effekt).parameters, true) ?? (beschreibung.einheit === '%' ? prozent(n)
        : `${zahl}${beschreibung.einheit ? `${beschreibung.einheit.startsWith(':') ? '' : ' '}${beschreibung.einheit}` : ''}`);
      regler.setAttribute('aria-valuetext', wert.value);
    };
    // Zeigen – Hören – Behalten: Ein Wertregler zeigt im Ereignis, hört je Bild über `live` und behält beim
    // Loslassen. Zahlenfelder zum Tippen hören nicht im Zug (ein halb getippter Wert ist keiner), schicken ihren Wert
    // aber beim Bestätigen über denselben leichten Weg.
    let fehlerImZug = false;
    let fehlerZeile = null;
    // Wer auf eine Absage wartet, die erst nach dem Behalten kommt (der Endbefehl in der Wiederholung nach
    // `ueberlastet`): Der Adapter holt dann das Klangladen nach (`seq-editor-projekt.js`).
    let spaeterFehler = null;
    const zug = beschreibung.typ === 'auswahl' ? null : liveZug({
      element: regler,
      live: (n) => (typeof live === 'function' && stand
        ? live({ effekt: effektAktuell() ?? effekt, feld: beschreibung.feld, objekt: beschreibung.objekt ?? null, wert: n, stand })
        : null),
      ende: (n) => behalteWert(effekt.id, beschreibung, n, { live: typeof live === 'function', fehler: () => fehlerImZug,
        nachFehler: (fn) => { spaeterFehler = fn; } }),
      sende: (befehl) => (typeof sendeLive === 'function' ? sendeLive(befehl) : false),
      beiFehler: (satz) => {
        fehlerImZug = true;
        if (!fehlerZeile) {
          fehlerZeile = element('small', 'schnitt-fx-parameter-hilfe');
          fehlerZeile.dataset.art = 'fehler';
          fehlerZeile.setAttribute('role', 'alert');
          zeile.append(fehlerZeile);
        }
        fehlerZeile.textContent = satz;
        const f = spaeterFehler;
        spaeterFehler = null;
        try { f?.(satz); } catch { /* Ein Fehler beim Nachholen darf die Fehlerzeile nicht verlieren. */ }
      },
    });
    regler.addEventListener('input', () => {
      zeigeWert();
      if (!zug || beschreibung.typ === 'zahl') return;
      const n = liesWert();
      if (!Number.isFinite(n)) return;
      if (!zug.laeuft) {
        fehlerImZug = false;
        fehlerZeile?.remove();
        fehlerZeile = null;
      }
      zug.wert(n);
    });
    regler.addEventListener('change', () => {
      if (zug) {
        const n = liesWert();
        if (Number.isFinite(n)) zug.ende(n);
        zeigePassende();
        return;
      }
      const neu = beschreibung.feld === 'sidechainTrackId' ? (regler.value || null) : regler.value;
      // Der Effekt, wie er jetzt steht.
      const jetzt = effektAktuell() ?? effekt;
      if (neu === wertDes(jetzt, beschreibung)) return;
      const payload = beschreibung.objekt === 'parameters'
        ? { parameters: effektParameterSetzen(jetzt, beschreibung.feld, neu) }
        : { [beschreibung.feld]: neu };
      if (payload.parameters === null) {
        sage('Die gespeicherten Effektparameter sind unvollständig; bitte den Effekt neu laden.');
        return;
      }
      void tat({ tat: 'effektSetzen', spurId, effektId: effekt.id, ...payload }, `${beschreibung.wort} geändert`);
    });
    if (beschreibung.typ !== 'auswahl' && beschreibung.typ !== 'stufen') setzeWert(bisher ?? beschreibung.min);
    zeigeWert();
    if (zug) felder.set(beschreibung.feld, { regler, zeigeWert, zug, zeile, nur: beschreibung.nur ?? null, lies: liesWert, setze: setzeWert });
    return zeile;
  }
  /** Regler, die nur in einer Art oder nur ohne Takt etwas tun, stehen nur dann da. */
  function zeigePassende() {
    const jetzt = { ...effektAktuell()?.parameters, ...Object.fromEntries([...felder].map(([feld, f]) => [feld, f.lies()])) };
    for (const f of felder.values()) if (f.nur) f.zeile.hidden = !f.nur(jetzt);
  }

  /** Die Regler des gewählten Effekts nach Feld, für die Anzeigen, die sie als Griff mitführen. */
  const felder = new Map();
  let bild = null, bildWunsch = 0;
  /** Die sechzehn Vokale im Bild von „Sprechen“ und die Auswahl darunter, die ihnen folgt. */
  let vokalFolge = null, zeigeFolge = null;
  function bildWeg() { bild?.weg?.(); bild = null; vokalFolge = null; zeigeFolge = null; felder.clear(); cancelAnimationFrame(bildWunsch); bildWunsch = 0; }
  /** Nur mit einer Zeitlinie und nur, solange das Fenster offen ist. */
  function jeBildStarten(fn) {
    if (!lage) return;
    const jeBild = () => { bildWunsch = 0; if (!bild || panel.hidden) return; fn(); bildWunsch = requestAnimationFrame(jeBild); };
    bildWunsch = requestAnimationFrame(jeBild);
  }
  /** Die Anzeige über den Reglern: die Filterkurve als großer Griff oder das Schrittbild des Takttors. */
  function anzeigeFuer(effekt) {
    const lebend = () => effektAktuell() ?? effekt;
    if (effekt.kind === 'filter') {
      const zug = Object.fromEntries(['cutoffHz', 'resonanceQ'].map((feld) => {
        const zeig = (n) => { const f = felder.get(feld); if (f) { f.regler.value = String(n); f.zeigeWert(); } return f; };
        return [feld, { wert: (n) => zeig(n)?.zug.wert(n), ende: (n) => zeig(n)?.zug.ende(n) }];
      }));
      bild = baueFilterBild({ zug, lies: () => { const e = lebend(); return { mode: e.parameters.mode, cutoffHz: e.parameters.cutoffHz, resonanceQ: e.parameters.resonanceQ, mix: e.mix }; } });
      for (const feld of ['cutoffHz', 'resonanceQ', 'mix']) felder.get(feld)?.regler.addEventListener('input', (e) => { const n = Number(e.target.value); if (n > 0 || feld === 'mix') bild?.setze({ [feld]: n }); });
      // Führt eine Fahrt die Grenzfrequenz, wandert die Kurve mit: Man sieht, was man hört.
      let merk = null;
      jeBildStarten(() => {
        const l = lage(stand?.dokument);
        if (!l) { bild.fahrt(null); return; }
        if (merk?.p !== l.projekt || merk?.m !== l.muster) merk = { p: l.projekt, m: l.muster, bahn: fahrtBahn(l.projekt, spurId, fxKennung(effekt.id, 'cutoffHz'), l.muster) };
        bild.fahrt(merk.bahn ? fahrtWertBei(merk.bahn, { kurve: 'log', min: 20, max: 20_000 }, l.tick) : null);
      });
      return bild.el;
    }
    if (spureffekt(effekt.kind)) return spurbildFuer(effekt);
    if (effekt.kind !== 'gate') return null;
    const schicke = (feld, wert) => { const b = typeof live === 'function' && stand ? live({ effekt: lebend(), feld, objekt: 'parameters', wert, stand }) : null; if (b) sendeLive?.(b); };
    bild = baueTakttor({ parameters: effekt.parameters, quellen: torquellen?.(stand.dokument, spurId) ?? [],
      bpm, lage: () => lage?.(stand?.dokument) ?? null, live: schicke,
      behalte: (neu, wort) => behalteTor(effekt.id, neu, wort),
      umbau: (neu, wort) => { void tat({ tat: 'effektSetzen', spurId, effektId: effekt.id, parameters: neu }, wort); } });
    for (const feld of ['depth', 'openMs', 'closeMs', 'gloss']) felder.get(feld)?.regler.addEventListener('input', (e) => bild?.setze(feld, Number(e.target.value)));
    jeBildStarten(() => bild.lauf());
    return bild.el;
  }
  /** Das Bild eines Spureffekts: Es stellt die Regler darunter, und die Regler stellen das Bild. */
  function spurbildFuer(effekt) {
    let l = null, merk = null;
    bild = baueSpurbild({ art: effekt.kind, werte: { mix: effekt.mix, ...spurWerte(effekt) },
      stelle: (feld, n, fertig) => { const f = felder.get(feld); f?.setze(n); if (fertig) f?.zug.ende(n); else f?.zug.wert(n); },
      ort: () => ({ laeuft: Boolean(l), beat: l ? l.tick / (l.ppq || 960) : 0, sekunden: performance.now() / 1000, bpm: bpm() }) });
    for (const [feld, f] of felder) f.regler.addEventListener('input', () => bild?.setze({ [feld]: f.lies() }));
    const wahl = spureffekt(effekt.kind).wahlen.find((w) => w.folge);
    if (wahl) {
      vokalFolge = baueVokalFolge({ wort: wahl.wort, zeige: (folge) => { bild?.setze({ [wahl.feld]: folge }); zeigeFolge?.(folge); },
        behalte: (folge, danach) => behalteFolge(effekt.id, wahl, folge, danach),
        // Im Stand zeigt das Bild den Vokal unter dem Zeiger, im Lauf den, der klingt.
        schwebe: (i) => bild?.setze({ zeigt: l ? undefined : i ?? undefined }) });
      vokalFolge.setze(effekt.parameters[wahl.feld]);
      bild.el.dataset.folge = 'true';
      bild.el.append(vokalFolge.el);
    }
    // Führt eine Fahrt einen Regler, zeigt das Bild ihren Wert: Man sieht, was man hört.
    jeBildStarten(() => {
      const war = l;
      l = lage(stand?.dokument);
      if (vokalFolge) {
        if (l && !war) bild.setze({ zeigt: undefined });
        vokalFolge.brenne(l ? l.tick / (l.ppq || 960) / (Number((effektAktuell() ?? effekt).parameters.stepBeats) || 0.25) : null);
      }
      if (!l) { if (war) bild.lauf(null); return; }
      if (merk?.p !== l.projekt || merk?.m !== l.muster) {
        merk = { p: l.projekt, m: l.muster, bahnen: [...felder.keys()].map((feld) => { const k = fxKennung(effekt.id, feld); return [feld, fahrtBahn(l.projekt, spurId, k, l.muster), fxParam(l.projekt, spurId, fxAus(k))]; }).filter(([, bahn, par]) => bahn && par) };
      }
      bild.lauf(merk.bahnen.length ? Object.fromEntries(merk.bahnen.map(([feld, bahn, par]) => [feld, fahrtWertBei(bahn, par, l.tick)]).filter(([, w]) => w !== null)) : null);
    });
    return bild.el;
  }
  /** Sichert eine Folge von Vokalen: Nichts wird gesperrt oder neu gezeichnet, der letzte Stand wartet auf seine Reihe. */
  function behalteFolge(id, wahl, folge, danach) {
    if (!stand || !spurId) return;
    if (busy) { nachgereicht.set(`${id}\u0000${wahl.feld}`, () => behalteFolge(id, wahl, folge, danach)); return; }
    const effekt = effekteVonSpur(stand.dokument, spurId).find((e) => e.id === id);
    const parameters = effekt && effektParameterSetzen(effekt, wahl.feld, folge);
    if (!parameters || effekt.parameters[wahl.feld] === folge) { danach(effekt?.parameters[wahl.feld]); return; }
    void tat({ tat: 'effektSetzen', spurId, effektId: id, parameters }, `${wahl.wort} geändert`, { wert: true }).then(() => danach(effektAktuell()?.parameters[wahl.feld]));
  }
  /** Sichert die Schritte des Takttors wie einen Wertregler: nichts gesperrt, der letzte Stand wartet auf seine Reihe. */
  function behalteTor(id, neu, wort) {
    if (!stand || !spurId) return;
    if (busy) { nachgereicht.set(`${id}\u0000steps`, () => behalteTor(id, neu, wort)); return; }
    const effekt = effekteVonSpur(stand.dokument, spurId).find((e) => e.id === id);
    if (!effekt) return;
    // Tiefe, Flanken und Glanz gehören ihren eigenen Reglern, außer eine Vorlage hat sie gesetzt: Dann stehen sie im Bild.
    for (const feld of ['depth', 'openMs', 'closeMs', 'gloss']) { const f = felder.get(feld); if (f) { f.regler.value = String(neu[feld]); f.zeigeWert(); } }
    void tat({ tat: 'effektSetzen', spurId, effektId: id, parameters: neu }, wort, { wert: true, live: typeof live === 'function' });
  }

  /**
   * Behalten eines Wertreglers: aus dem Effekt, wie er jetzt bestätigt ist — ein zweiter Regler desselben Effekts
   * darf den ersten nicht zurückdrehen —, als Werttat. Läuft schon eine Tat, wartet dieser Wert (je Effekt und
   * Feld der letzte) und geht danach.
   */
  function behalteWert(id, beschreibung, n, liveArt) {
    if (!stand || !spurId) return;
    if (busy) {
      nachgereicht.delete(`${id}\u0000${beschreibung.feld}`);
      nachgereicht.set(`${id}\u0000${beschreibung.feld}`, () => behalteWert(id, beschreibung, n, liveArt));
      return;
    }
    const effekt = effekteVonSpur(stand.dokument, spurId).find((e) => e.id === id);
    if (!effekt) return;
    if (n === Number(wertDes(effekt, beschreibung))) return;
    const payload = beschreibung.objekt === 'parameters'
      ? { parameters: effektParameterSetzen(effekt, beschreibung.feld, n) }
      : { [beschreibung.feld]: n };
    if (payload.parameters === null) {
      sage('Die gespeicherten Effektparameter sind unvollständig; bitte den Effekt neu laden.');
      return;
    }
    void tat({ tat: 'effektSetzen', spurId, effektId: id, ...payload }, `${beschreibung.wort} geändert`,
      { wert: true, felder: [beschreibung.feld], ...liveArt });
  }

  /** Die nächste wartende Werttat, falls die laufende fertig ist. */
  function naechsteWerttat() {
    if (busy || !nachgereicht.size) return;
    const [schluessel, weiter] = nachgereicht.entries().next().value;
    nachgereicht.delete(schluessel);
    weiter();
  }

  function zeichneRegler() {
    bildWeg();
    const effekt = effektAktuell();
    panel.dataset.art = effekt?.kind ?? '';
    if (!effekt) {
      reglerTitel.textContent = 'Gewählter Effekt';
      regler.replaceChildren(element('p', 'schnitt-fx-leer', stand
        ? 'Einen Effekt in der Liste wählen, um ihn einzustellen.'
        : 'Der bestätigte Effektstand ist nicht verfügbar.'));
      aktivFeld.checked = false;
      umgangenFeld.checked = false;
      return;
    }
    aktivFeld.checked = effekt.enabled !== false;
    umgangenFeld.checked = effekt.bypassed === true;
    const beschreibungen = effektParameter(effekt.kind);
    const index = effekteVonSpur(stand.dokument, spurId).findIndex((e) => e.id === effekt.id);
    reglerTitel.textContent = `${typWort(effekt.kind)} einstellen · ${index + 1}`;
    if (!beschreibungen) {
      regler.replaceChildren(element('p', 'schnitt-fx-leer', `Für „${typWort(effekt.kind)}“ sind die Einstellungen in dieser Version nicht verfügbar. Die Effektzeile kann weiter verschoben oder entfernt werden.`));
      aktivFeld.disabled = true;
      umgangenFeld.disabled = true;
      return;
    }
    if (!effektParameterVollstaendig(effekt)) {
      regler.replaceChildren(element('p', 'schnitt-fx-leer', 'Die gespeicherten Effektparameter sind unvollständig. Diese Einstellungen bleiben gesperrt, damit keine Werte geraten werden.'));
      aktivFeld.disabled = true;
      umgangenFeld.disabled = true;
      return;
    }
    aktivFeld.checked = effekt.enabled !== false;
    umgangenFeld.checked = effekt.bypassed === true;
    aktivFeld.disabled = busy || !stand;
    umgangenFeld.disabled = busy || !stand;
    regler.replaceChildren(...beschreibungen.filter((d) => !d.versteckt).map((d) => feldFuer(effekt, d)));
    if (effektRezepte(effekt.kind)) regler.prepend(rezeptWahl(effekt));
    const anzeige = anzeigeFuer(effekt);
    if (anzeige) regler.prepend(anzeige);
    zeigePassende();
    if (mitSidechain && effekt.kind === 'compressor') {
      const optionen = sidechainQuellen(stand.dokument, spurId).map((id) => ({ wert: id,
        wort: stand.dokument.tracks.find((t) => t.id === id)?.name || id }));
      regler.append(feldFuer(effekt, { feld: 'sidechainTrackId', objekt: 'parameters', typ: 'auswahl',
        wort: 'Sidechainquelle', hilfe: 'Eine andere Spur steuert die Absenkung. Abgriff nach Kanal und Fader; stumme Quellen steuern nicht. Rückkopplungen sind gesperrt.',
        optionen: [{ wert: '', wort: 'Eigenes Signal' }, ...optionen] }));
    }
    const erklaerung = spureffekt(effekt.kind)?.hinweis ?? {
      filter: 'Bei 0 % bleibt das Eingangssignal unverändert. Der bestehende Spurfilter bleibt davon getrennt.',
      saturation: 'Bearbeitet linken und rechten Kanal getrennt. 0 dB Antrieb bleibt neutral.',
      distortionChain: 'Zerrt nur über der Körpergrenze, doppelt überabgetastet; der Bass darunter bleibt trocken. Latenz 0,8 ms.',
      movement: 'Bewegt nur, was über 120 Hz liegt; Bass und Kick bleiben, wo sie sind. Das Rezept wählt die Art.',
      gate: 'Klick schaltet einen Schritt, hoch und runter ziehen stellt seine Höhe, über die Grenze ziehen bindet.',
      compressor: mitSidechain
        ? 'Erfasst beide Stereokanäle der gewählten Quelle gekoppelt. Verhältnis 1:1 und 0 dB Ausgleich bleiben neutral.'
        : 'Erfasst beide Stereokanäle gekoppelt; es gibt keine externe Sidechain. Verhältnis 1:1 und 0 dB Ausgleich bleiben neutral.',
    }[effekt.kind];
    if (erklaerung) regler.append(element('p', 'schnitt-fx-parameter-hilfe', erklaerung));
    if (spureffekt(effekt.kind) && mitSidechain) regler.append(element('p', 'schnitt-fx-parameter-hilfe', 'Die Mischung und die Regler lassen sich in der Automationsbahn wählen.'));
    if (['filter', 'saturation', 'compressor'].includes(effekt.kind)) {
      regler.append(element('p', 'schnitt-fx-parameter-hilfe', mitSidechain
        ? 'Trocken/Nass und die numerischen Klangparameter lassen sich in der Automationsbahn wählen.'
        : 'Nur der Trocken/Nass-Anteil lässt sich derzeit automatisieren.'));
    }
    // Beim Verzerrer heißt der Anteil „Mischung“: derselbe Satz mit seinem Wort.
    if (effekt.kind === 'movement') {
      regler.append(element('p', 'schnitt-fx-parameter-hilfe', mitSidechain
        ? 'Mischung, Tempo, Tiefe, Breite und Farbe lassen sich in der Automationsbahn wählen.'
        : 'Nur die Mischung lässt sich derzeit automatisieren.'));
    }
    if (effekt.kind === 'distortionChain') {
      regler.append(element('p', 'schnitt-fx-parameter-hilfe', mitSidechain
        ? 'Die Mischung und alle Regler lassen sich in der Automationsbahn wählen.'
        : 'Nur die Mischung lässt sich derzeit automatisieren.'));
    }
  }

  /** Rezept des Verzerrers oder der Bewegung: setzt Mischung und alle Regler in einer Tat (ein Rückgängig-Schritt). */
  function rezeptWahl(effekt) {
    const zeile = element('label', 'schnitt-fx-parameter');
    const wahl = document.createElement('select');
    wahl.classList.add('schnitt-fx-parameter-control');
    wahl.dataset.feld = 'rezept';
    wahl.setAttribute('aria-label', `Rezept des Effekts ${typWort(effekt.kind)}`);
    const leer = element('option', '', effekt.kind === 'movement' ? `${bewegungArtName(effekt.parameters)} · Rezept wählen …` : 'Rezept wählen …');
    leer.value = '';
    wahl.append(leer, ...effektRezepte(effekt.kind).map((r) => {
      const option = element('option', '', r.wort);
      option.value = r.kennung;
      return option;
    }));
    wahl.addEventListener('change', () => {
      const inhalt = effektRezeptTat(effektAktuell() ?? effekt, wahl.value);
      if (!inhalt) return;
      const wort = effektRezepte(effekt.kind).find((r) => r.kennung === wahl.value)?.wort ?? '';
      void tat({ tat: 'effektSetzen', spurId, effektId: effekt.id, ...inhalt }, `Rezept „${wort}“ gesetzt`);
    });
    zeile.append(element('span', 'schnitt-fx-parameter-wort', 'Rezept'), wahl,
      element('small', 'schnitt-fx-parameter-hilfe', 'Setzt Mischung und alle Regler auf einmal; Rückgängig nimmt es in einem Schritt zurück.'));
    return zeile;
  }

  function zeichne() {
    zeigeListe();
    zeichneRegler();
    gesperrt(busy);
  }

  function fokusAbsicht(inhalt) {
    const aktiv = document.activeElement;
    const zeile = aktiv?.closest?.('.schnitt-fx-zeile');
    const id = zeile?.dataset.effektId ?? inhalt.effektId ?? null;
    if (aktiv?.matches?.('.schnitt-fx-parameter-control')) return { art: 'regler', id, feld: aktiv.dataset.feld };
    if (aktiv?.matches?.('input[type="checkbox"]')) return { art: 'schalter', beschriftung: aktiv.getAttribute('aria-label') };
    if (aktiv?.matches?.('.schnitt-fx-auswahl')) return { art: 'auswahl', id };
    if (aktiv?.matches?.('.schnitt-fx-kurz')) return { art: 'zeilenknopf', id, beschriftung: aktiv.getAttribute('aria-label') };
    if ([...anlegen.values()].includes(aktiv)) return { art: 'hinzufuegen' };
    return null;
  }

  function zeileFuer(id) {
    return [...liste.querySelectorAll('.schnitt-fx-zeile')].find((zeile) => zeile.dataset.effektId === id) ?? null;
  }

  function fokusZiel(absicht, inhalt, neuerNachbar, artNachEntfernen) {
    if (!absicht) return null;
    if (inhalt.tat === 'effektAnlegen' || absicht.art === 'hinzufuegen') {
      return zeileFuer(inhalt.tat === 'effektAnlegen' ? effektId : absicht.id)?.querySelector('.schnitt-fx-auswahl') ?? null;
    }
    if (inhalt.tat === 'effektEntfernen') {
      const nachbar = zeileFuer(neuerNachbar)?.querySelector('.schnitt-fx-auswahl');
      if (nachbar) return nachbar;
      return anlegen.get(artNachEntfernen) ?? anlegen.values().next().value ?? null;
    }
    if (absicht.art === 'regler') {
      return absicht.id === effektId ? [...regler.querySelectorAll('.schnitt-fx-parameter-control')]
        .find((feld) => feld.dataset.feld === absicht.feld) ?? null : null;
    }
    if (absicht.art === 'schalter') {
      return [...panel.querySelectorAll('input[type="checkbox"]')]
        .find((feld) => feld.getAttribute('aria-label') === absicht.beschriftung) ?? null;
    }
    const zeile = zeileFuer(absicht.id);
    if (!zeile) return null;
    const gleich = [...zeile.querySelectorAll('button')]
      .find((knopf) => knopf.getAttribute('aria-label') === absicht.beschriftung);
    return gleich && !gleich.disabled ? gleich : zeile.querySelector('.schnitt-fx-auswahl');
  }

  /**
   * `option.wert`: eine Werttat — kein Regler wird gesperrt oder neu gebaut, und das Ergebnis aktualisiert nur
   * Stand, Liste und Sperren.
   */
  async function tat(inhalt, erfolg, option = {}) {
    if (busy || !stand || !spurId) return;
    const werttat = option.wert === true;
    const meinBesitz = besitz;
    const vorherigeAuswahl = effektId;
    const absicht = fokusAbsicht(inhalt);
    const effekteVorTat = effekteVonSpur(stand.dokument, spurId);
    const entfernteIndex = inhalt.tat === 'effektEntfernen'
      ? effekteVorTat.findIndex((e) => e.id === inhalt.effektId) : -1;
    const entfernungsNachbar = entfernteIndex < 0 ? null
      : (effekteVorTat[entfernteIndex + 1]?.id ?? effekteVorTat[entfernteIndex - 1]?.id ?? null);
    const entfernteArt = entfernteIndex < 0 ? null : effekteVorTat[entfernteIndex].kind;
    busy = true;
    if (werttat) {
      // Nur die Struktur ruht, die Wertregler bleiben greifbar.
      tuerenStellen();
      for (const b of [...anlegen.values(), aktivFeld, umgangenFeld, zurueck, wieder,
        ...panel.querySelectorAll('.schnitt-fx-zeile button, .schnitt-fx-regler select')]) b.disabled = true;
    } else gesperrt(true);
    const absichtStand = intentEpoch;
    ablauf('Änderung wird bei der Engine übernommen …');
    try {
      // Nur eine neuere Revision, kein anderes Ziel: erst den Stand neu lesen. Ist die
      // Effektfolge dieser Spur dieselbe geblieben, gilt der Griff dem frischen Stand;
      // hat sie sich geändert, zeigt das Fenster sie und bittet um den Griff noch einmal
      // — nichts wirkt auf etwas Ungesehenes.
      const jetzt = schliessenBeiRevision ? null : projektStand();
      if (jetzt && jetzt.name === stand.name && jetzt.revision !== stand.revision) {
        const frisch = await leseSchnittEffektStand();
        if (meinBesitz !== besitz || panel.hidden) return;
        const folge = (s) => JSON.stringify(effekteVonSpur(s.dokument, spurId));
        const gleich = folge(frisch) === folge(stand);
        stand = frisch;
        if (!gleich) {
          if (!effekteVonSpur(stand.dokument, spurId).some((e) => e.id === effektId)) effektId = effekteVonSpur(stand.dokument, spurId)[0]?.id ?? null;
          busy = false;
          nachgereicht.clear();
          zeichne();
          sage('Die Effektfolge wurde inzwischen geändert und ist jetzt aktuell – den Griff bitte noch einmal.');
          return;
        }
      }
      const neu = await sendeSchnittEffektTat(stand, inhalt, werttat ? option : undefined);
      if (meinBesitz !== besitz || panel.hidden) return;
      stand = neu;
      if (inhalt.tat === 'effektAnlegen') effektId = neu.effektId;
      else if (inhalt.tat === 'effektEntfernen') effektId = vorherigeAuswahl === inhalt.effektId ? entfernungsNachbar : vorherigeAuswahl;
      else effektId = vorherigeAuswahl;
      busy = false;
      ablauf(erfolg);
      if (werttat) {
        // Die Regler bleiben stehen: Die Hand kann schon am nächsten ziehen.
        zeigeListe();
        gesperrt(false);
        naechsteWerttat();
        return;
      }
      zeichne();
      naechsteWerttat();
      if (intentEpoch === absichtStand && meinBesitz === besitz && !panel.hidden) {
        const ziel = fokusZiel(absicht, inhalt, entfernungsNachbar, entfernteArt);
        if (ziel && !ziel.disabled && ziel.isConnected) ziel.focus({ preventScroll: true });
      }
    } catch (e) {
      if (meinBesitz !== besitz || panel.hidden) return;
      busy = false;
      nachgereicht.clear();
      tuerenStellen();
      veralteteSicht(`${e.message ?? e} Der angezeigte Stand wurde verworfen; schliesse und öffne Effekte erneut.`);
    }
  }

  aktivFeld.addEventListener('change', () => {
    const effekt = effektAktuell();
    if (effekt && aktivFeld.checked !== (effekt.enabled !== false)) {
      void tat({ tat: 'effektSetzen', spurId, effektId: effekt.id, enabled: aktivFeld.checked },
        aktivFeld.checked ? 'Effekt eingeschaltet' : 'Effekt ausgeschaltet');
    }
  });
  umgangenFeld.addEventListener('change', () => {
    const effekt = effektAktuell();
    if (effekt && umgangenFeld.checked !== (effekt.bypassed === true)) {
      void tat({ tat: 'effektSetzen', spurId, effektId: effekt.id, bypassed: umgangenFeld.checked },
        umgangenFeld.checked ? 'Effekt umgangen' : 'Effekt wieder hörbar');
    }
  });

  function aktuelleWahl(kennung, z) {
    if (wahlAdapter) return wahlAdapter(kennung, z);
    if (!z) return { spur: null, wort: '' };
    if (kennung === 'spur' && !z.ids.length && Number.isInteger(z.spur) && z.modell.spuren[z.spur]) {
      return { spur: z.spur, wort: `Spur ${z.spur + 1} · ${z.modell.spuren[z.spur].name}` };
    }
    if (kennung === 'clip') {
      const c = z.ids.length === 1 ? z.modell.clips.find((k) => k.id === z.ids[0]) : null;
      return c ? { spur: c.spur, wort: [c.name || c.pfad.split(/[\\/]/).pop(), `Spur ${c.spur + 1}`, z.modell.spuren[c.spur]?.name].filter((w, i, alle) => w && alle.indexOf(w) === i).join(' · ') }
        : { spur: null, wort: '' };
    }
    if (kennung === 'clips' && z.ids.length > 1) {
      const clips = z.modell.clips.filter((c) => z.ids.includes(c.id));
      const spuren = [...new Set(clips.map((c) => c.spur))];
      if (spuren.length !== 1) return { spur: null, wort: '' };
      const spur = spuren[0];
      return { spur, wort: `${clips.length} Clips · Spur ${spur + 1} · ${z.modell.spuren[spur]?.name ?? ''}` };
    }
    return { spur: null, wort: '' };
  }

  function schliesse() {
    besitz += 1;
    bildWeg();
    nachgereicht.clear();
    panel.hidden = true;
    stand = null;
    spurId = null;
    effektId = null;
    busy = false;
    tuerenStellen();
    liste.replaceChildren();
    regler.replaceChildren();
    if (dialogOeffner?.isConnected) dialogOeffner.focus({ preventScroll: true });
    dialogOeffner = null;
  }

  async function oeffne(kennung, aufrufer) {
    const z = zustand();
    const wahl = aktuelleWahl(kennung, z);
    if (wahl.spur === null) {
      melde('Effekte brauchen genau eine sichtbare Audiospur.');
      return;
    }
    const sperre = sperrSatz?.(wahl.spur);
    if (sperre) {
      melde(sperre);
      return;
    }
    if (!panel.hidden) schliesse();
    const meinBesitz = ++besitz;
    dialogOeffner = aufrufer;
    spurIndex = wahl.spur;
    effektId = null;
    stand = null;
    spurId = null;
    quelle.textContent = wahl.wort;
    titel.textContent = 'Effekte';
    sage('Bestätigten Effektstand lesen …');
    liste.replaceChildren();
    regler.replaceChildren();
    panel.hidden = false;
    fenster = begrenzeFenster({ x: Math.max(12, (window.innerWidth - 390) / 2), y: Math.max(12, (window.innerHeight - 470) / 2) });
    setzeFenster(fenster);
    schliessen.focus({ preventScroll: true });
    gesperrt(true);
    try {
      const gelesen = await leseSchnittEffektStand();
      if (meinBesitz !== besitz || panel.hidden) return;
      const aktuell = aktuelleWahl(kennung, zustand());
      const projekt = projektStand();
      if (aktuell.spur !== wahl.spur || aktuell.wort !== wahl.wort
        || projekt.name !== gelesen.name || projekt.revision !== gelesen.revision || projekt.nr !== gelesen.nr) {
        throw Error('Auswahl oder Projekt wurde beim Lesen geändert. Effekte erneut öffnen.');
      }
      const ids = spurIds(gelesen.dokument);
      spurId = ids[spurIndex] ?? null;
      if (!spurId) throw Error('Diese Schnittspur ist im bestätigten Projekt keine Root-Audiospur. Erst die Fläche passend sichern.');
      if (spurMehrfachGenutzt(gelesen.dokument, spurId)) {
        throw Error('Diese Audiospur wird von mehreren Abschnitten geteilt. Für gezielte Effekteinstellungen muss sie zuerst einzeln vorliegen.');
      }
      stand = gelesen;
      // Der Signalweg ist ein Hinweis an der Überschrift; als Zeile bleibt nur der Grund für eine kleinere Auswahl.
      if (gelesen.weg) {
        listeKopf.title = gelesen.weg;
        hilfe.textContent = !alleArten && artenGrund ? artenGrund : '';
        hilfe.hidden = !hilfe.textContent;
      }
      const fx = effekteVonSpur(stand.dokument, spurId);
      effektId = fx[0]?.id ?? null;
      busy = false;
      zeigeZahl(fx.length);
      zeichne();
    } catch (e) {
      if (meinBesitz !== besitz || panel.hidden) return;
      veralteteSicht(e.message ?? String(e));
    }
  }

  panel.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      schliesse();
      return;
    }
    // Strg+Z und Strg+Y drücken die Knöpfe dieses Fensters; ist einer gesperrt, geschieht nichts, auch nicht im Stück darunter.
    const wunsch = mitVerlauf ? verlaufWunsch(e) : null;
    if (wunsch) { e.preventDefault(); (wunsch === 'wiederholen' ? wieder : zurueck).click(); }
    e.stopPropagation();
  });
  window.addEventListener('resize', () => { if (!panel.hidden) setzeFenster(fenster); });
  section(clipAnsicht, 'clip');
  section(spurAnsicht, 'spur');

  return {
    oeffne, schliesse,
    zeige(art, z) {
      const proj = projektStand();
      let wahl;
      if (wahlAdapter) wahl = aktuelleWahl(art, z);
      else if (art === 'clip' || art === 'clips') wahl = aktuelleWahl(art, z);
      else if (art === 'spur') wahl = aktuelleWahl('spur', z);
      else wahl = { spur: null, wort: '' };
      const neu = {
        art,
        spur: wahl.spur,
        wort: wahl.wort,
        projekt: proj.name,
        revision: proj.revision,
      };
      // Im Sequenzer zählt nur ein anderes Ziel (Stimme, Projekt), nicht die Revision
      // und nicht der Kanalname im Wort.
      const gewechselt = schliessenBeiRevision
        ? JSON.stringify(neu) !== JSON.stringify(sicht)
        : neu.art !== sicht.art || neu.spur !== sicht.spur || neu.projekt !== sicht.projekt;
      sicht = neu;
      for (const tuer of tueren) {
        const passend = tuer.kennung === 'spur' ? art === 'spur' : (art === 'clip' || art === 'clips');
        const sperre = wahl.spur === null ? null : sperrSatz?.(wahl.spur);
        tuer.tuere.hidden = !passend;
        tuer.auf.disabled = !passend || wahl.spur === null || Boolean(sperre) || busy;
        // Wem die Kette gehört, sagt der Titel der Taste; eine Zeile braucht nur, was sie sperrt.
        tuer.hinweis.textContent = sperre ?? (wahl.spur === null ? 'Wähle einen Clip auf einer Audiospur oder eine einzelne Spur.' : '');
        tuer.auf.title = sperre ?? wahl.wort ?? '';
        tuer.auf.setAttribute('aria-label', sperre
          ? `Effekte gesperrt: ${sperre}`
          : (wahl.spur === null
            ? 'Effekte sind erst mit einer einzelnen Audiospur verfügbar'
            : `Effekte für ${wahl.wort} öffnen`));
      }
      if (gewechselt && !panel.hidden) {
        const gleicherZielplatz = neu.spur === spurIndex && neu.projekt === stand?.name;
        if (!busy || !gleicherZielplatz) schliesse();
      }
    },
  };
}
