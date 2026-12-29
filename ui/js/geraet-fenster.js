// Der Rahmen eines Gerätefensters: Kopf als Typenschild (Plakette in Gerätefarbe mit Gerätebild und Name links,
// Presetleiste auf der Fenstermitte, Einklappen und Schließen rechts); Inhalt (die Front); Fuß mit Muster und
// Schreibstand als Symbol.
//
// Der Rahmen kennt weder Noten noch Werte.
import { ziehe } from './ziehen.js';
import { symbol } from './symbole.js';
import { geraeteArt } from './geraet-katalog.js';
import { geraetFarbeVon } from './seq-geraete-rack.js';
import { PEGEL_PARAM, baueKnopf } from './geraet-regler.js';
import { LETHE_ABSCHNITTE } from './geraet-front-lethe.js';

let zaehler = 0;

/** Worte des Schreibstands im Fuß; sichtbar steht ein Symbol, das Wort hören Vorleser (und bei Konflikt und Fehler steht es daneben). */
export const SCHREIBSTAND_TEXT = Object.freeze({
  gesichert: 'gesichert',
  sichert: 'sichert …',
  konflikt: 'Konflikt',
  fehler: 'nicht gesichert',
});

/** Symbol je Schreibstand: gesichert ein Haken, sichert die Verbindung, Konflikt und Fehler eine Warnung. */
const SCHREIBSTAND_SYMBOL = Object.freeze({ gesichert: 'haken', sichert: 'verbindet', konflikt: 'warnung', fehler: 'warnung' });

/**
 * Die Leuchtfarbe des Geräts auf dem Display: Das Display ist in beiden Themen dunkel, darauf gelten feste Werte je
 * Gerät. Schlüssel ist die Farbe aus dem Katalog (`artInfo.farbe`); was hier fehlt, leuchtet im Displaysignal.
 */
export const DISPLAY_FARBE = Object.freeze({
  'stimme-kick': 'familie-trommeln-display',
  'stimme-frei1': 'familie-trommeln-display',
  'stimme-frei3': 'familie-acid-display',
  'stimme-snare': 'familie-bass-display',
  'stimme-hihat': 'familie-uebergang-display',
});

/** Displayfarbe einer Katalogfarbe: Familienfarben tragen ihre als `<farbe>-display`. */
export const displayFarbe = (farbe) => (farbe.startsWith('familie-') ? `${farbe}-display` : DISPLAY_FARBE[farbe] ?? 'display-signal');

/**
 * Die Worte des Klangorts im Fensterkopf aus einer `klangLage`: `wort` hinter dem Namen („Muster 3“ oder „Alle
 * Muster“), `titel` der ganze Satz, `klingt` der Hinweis, wenn ein anderes Muster klingt („klingt in Muster 5“).
 */
export function klangText(lage) {
  if (!lage) return { art: 'grund', eigen: false, wort: '', titel: '', klingt: '', klingtTitel: '' };
  if (lage.art !== 'muster') {
    return { art: 'grund', eigen: false, wort: 'Alle Muster',
      titel: 'Die Regler gelten in allen Mustern (Grundklang)', klingt: '', klingtTitel: '' };
  }
  const nr = Number.isInteger(lage.nr) ? lage.nr : null;
  const name = nr ? `Muster ${nr}` : 'Muster';
  const titel = lage.eigen
    ? `${name}: eigener Klang — die Regler ändern nur ${name}`
    : `${name}: noch kein eigener Klang — der erste Regler legt ihn als Kopie des Grundklangs an und ändert nur ${name}`;
  const anderes = Number.isInteger(lage.klingtNr) ? lage.klingtNr : null;
  return {
    art: 'muster', eigen: !!lage.eigen, wort: name, titel,
    klingt: anderes ? `klingt in Muster ${anderes}` : '',
    klingtTitel: anderes ? `Es klingt gerade Muster ${anderes}: Drehen ändert ${name} und ist zu hören, sobald ${name} klingt` : '',
  };
}

/** „M1“: das Muster als kurze Marke (Nummer ab 1 wie am Pult); ohne Nummer leer. */
export function musterMarke(stand) {
  const n = stand?.musterNr;
  return Number.isInteger(n) && n > 0 ? `M${n}` : '';
}

/**
 * @param {{ geraet: { id: string, name: string, art: string }, artInfo?: object,
 *           beiSchliessen: () => void, beiEinklappen: (zu: boolean) => void, beiFormat?: () => void,
 *           zug: { lies: () => {x:number,y:number}, vorschau: (lage, laeuft) => void, ablegen: (lage) => void } }} optionen
 */
export function erstelleFensterRahmen({ geraet, artInfo = null, beiSchliessen, beiEinklappen, beiFormat = null, zug }) {
  const nr = ++zaehler;
  const fenster = document.createElement('section');
  fenster.className = 'geraet-fenster';
  fenster.dataset.geraetFenster = geraet.id;
  fenster.dataset.art = geraet.art;
  fenster.dataset.format = 'fenster';
  fenster.setAttribute('role', 'dialog');
  fenster.setAttribute('aria-modal', 'false');
  const farbe = geraetFarbeVon(geraet.art, artInfo && { geraetearten: [artInfo] });
  fenster.style.setProperty('--geraet-farbe', `var(--${farbe})`);
  fenster.style.setProperty('--geraet-farbe-display', `var(--${displayFarbe(farbe)})`);
  fenster.style.setProperty('--geraet-farbe-bogen', `var(--${displayFarbe(farbe).replace(/-display$/, '-bogen')})`);

  // Kopf als Typenschild: drei Spalten `1fr auto 1fr`, die Presetleiste steht damit auf der Fenstermitte.
  const kopf = document.createElement('header');
  kopf.className = 'geraet-kopf';
  const griff = document.createElement('div');
  griff.className = 'geraet-griff';
  griff.tabIndex = 0;
  // Der Name mit einem Streifen in Gerätefarbe; der Untertitel („Analoge Trommelmaschine“) steht im Titel.
  const plakette = document.createElement('div');
  plakette.className = 'geraet-plakette';
  plakette.title = artInfo?.untertitel || geraet.name;
  const titel = document.createElement('h2');
  titel.className = 'geraet-name';
  titel.id = `geraet-name-${nr}`;
  titel.textContent = geraet.name;
  fenster.setAttribute('aria-labelledby', titel.id);
  // Klang je Muster: hinter dem Namen, wessen Klang das Fenster zeigt und schreibt — „Muster 3“ mit dem Symbol des
  // eigenen Klangs oder „Alle Muster“ —, daneben, solange gerade ein anderes Muster klingt, der Hinweis „klingt in
  // Muster 5“: Drehen ist dann erst zu hören, wenn das bearbeitete Muster klingt.
  const klangort = document.createElement('span');
  klangort.className = 'geraet-klangort';
  klangort.hidden = true;
  const klangortBild = document.createElement('span');
  klangortBild.className = 'geraet-klangort-bild';
  klangortBild.setAttribute('aria-hidden', 'true');
  const klangortWort = document.createElement('span');
  klangortWort.className = 'geraet-klangort-wort';
  klangort.append(klangortBild, klangortWort);
  plakette.append(titel, klangort);
  const klingt = document.createElement('span');
  klingt.className = 'geraet-klingt';
  klingt.hidden = true;
  const klingtBild = document.createElement('span');
  klingtBild.className = 'geraet-klingt-bild';
  klingtBild.setAttribute('aria-hidden', 'true');
  klingtBild.append(symbol('audio', 14));
  const klingtWort = document.createElement('span');
  klingtWort.className = 'geraet-klingt-wort';
  klingt.append(klingtBild, klingtWort);
  griff.append(plakette, klingt);
  griff.setAttribute('aria-label', `${geraet.name} verschieben (Pfeiltasten)`);
  griff.setAttribute('aria-roledescription', 'Fensterkopf');

  const presetPlatz = document.createElement('div');
  presetPlatz.className = 'geraet-presetplatz';
  // Rechts eine eigene Gruppe: Laufpunkt (nur eingeklappt sichtbar), Einklappen, Schließen.
  const knoepfe = document.createElement('div');
  knoepfe.className = 'geraet-kopfknoepfe';
  const kopfLauf = document.createElement('span');
  kopfLauf.className = 'geraet-kopflauf';
  kopfLauf.setAttribute('aria-hidden', 'true');

  const einklappen = document.createElement('button');
  einklappen.type = 'button';
  einklappen.className = 'geraet-knopf-klein geraet-einklappen';
  einklappen.append(symbol('einklappen', 16));
  einklappen.setAttribute('aria-label', 'Einklappen');
  einklappen.title = 'Einklappen';
  einklappen.setAttribute('aria-expanded', 'true');
  const schliessen = document.createElement('button');
  schliessen.type = 'button';
  schliessen.className = 'geraet-knopf-klein geraet-schliessen';
  schliessen.append(symbol('x', 16));
  schliessen.setAttribute('aria-label', `${geraet.name} schließen`);
  schliessen.title = 'Schließen (Escape)';
  const format = document.createElement('button');
  format.type = 'button';
  format.className = 'geraet-knopf-klein geraet-format';
  format.hidden = !beiFormat;
  knoepfe.append(kopfLauf, format, einklappen, schliessen);
  kopf.append(griff, presetPlatz, knoepfe);

  const inhalt = document.createElement('div');
  inhalt.className = 'geraet-inhalt';
  // Fuß: links das Muster als Plakette („M1“), daneben der Meldeplatz der Front, rechts der Schreibstand als Symbol. Die Sätze dahinter (voller Ort,
  // Wort des Schreibstands) stehen für Vorleser im Element, sichtbar nur bei Konflikt und Fehler.
  const fuss = document.createElement('footer');
  fuss.className = 'geraet-fuss';
  const ort = document.createElement('span');
  ort.className = 'geraet-ort';
  ort.dataset.ort = '';
  const musterPlakette = document.createElement('span');
  musterPlakette.className = 'geraet-muster';
  musterPlakette.setAttribute('aria-hidden', 'true');
  musterPlakette.append(symbol('sequenzer', 16));
  const musterText = document.createElement('span');
  musterText.className = 'geraet-muster-nr';
  musterPlakette.append(musterText);
  musterPlakette.hidden = true;
  // Der volle Ort wechselt im Lauf mit jedem Schritt: Er ist der Name des Feldes und hat keinen Kasten, sonst wäre jeder
  // Schritt eine Layoutrunde.
  const ortVorleser = document.createElement('span');
  ortVorleser.id = `geraet-ort-${nr}`;
  ortVorleser.hidden = true;
  ort.setAttribute('role', 'img');
  ort.setAttribute('aria-labelledby', ortVorleser.id);
  ort.append(musterPlakette, ortVorleser);
  const stand = document.createElement('span');
  stand.className = 'geraet-schreibstand';
  stand.setAttribute('role', 'status');
  const standBild = document.createElement('span');
  standBild.className = 'geraet-stand-bild';
  standBild.setAttribute('aria-hidden', 'true');
  const standWort = document.createElement('span');
  standWort.className = 'geraet-stand-wort';
  stand.append(standBild, standWort);
  // Der Meldeplatz: Die Meldezeile der Front (`meldezeile()` in `geraet-front-trommel.js`) hängt sich hierher, eine
  // gedämpfte Zeile zwischen Muster und Schreibstand, statt über dem Fuß eine leere Zeile zu halten.
  const meldeplatz = document.createElement('span');
  meldeplatz.className = 'geraet-meldeplatz';
  fuss.append(ort, meldeplatz, stand);
  const zubehoer = document.createElement('div');
  zubehoer.className = 'geraet-zubehoer';
  fenster.append(kopf, inhalt, zubehoer, fuss);

  einklappen.addEventListener('click', () => beiEinklappen(fenster.dataset.zu !== 'ja'));
  schliessen.addEventListener('click', () => beiSchliessen());
  format.addEventListener('click', () => beiFormat?.());
  const zeigeFormat = (neu) => {
    const imDock = neu === 'dock';
    fenster.dataset.format = imDock ? 'dock' : 'fenster';
    // Im Dock ist der Rahmen ein Teil des Studios, kein Dialog darüber.
    fenster.setAttribute('role', imDock ? 'group' : 'dialog');
    if (imDock) fenster.removeAttribute('aria-modal'); else fenster.setAttribute('aria-modal', 'false');
    einklappen.hidden = imDock; schliessen.hidden = imDock;
    format.replaceChildren(symbol(imDock ? 'herausloesen' : 'dockleiste', 16));
    const satz = imDock ? 'Als Fenster herauslösen' : 'Ins Dock legen';
    format.setAttribute('aria-label', satz); format.title = satz;
    griff.setAttribute('aria-roledescription', imDock ? 'Gerätekopf' : 'Fensterkopf');
  };
  zeigeFormat('fenster');

  const zugLoesen = ziehe(griff, {
    schwelle: 4,
    schritt: 16,
    fein: 4,
    lies: zug.lies,
    bewege: (start, dx, dy) => ({ x: start.x + dx, y: start.y + dy }),
    vorschau: (lage, laeuft) => zug.vorschau(lage, laeuft),
    ablegen: (lage, info) => { if (info?.bewegt !== false) zug.ablegen(lage); },
  });

  let ortText = null;
  let musterGezeigt = null;
  let standText = null;
  let klangGezeigt = null;
  return {
    element: fenster,
    griff,
    presetPlatz,
    inhalt,
    zubehoer,
    /** `dock` oder `fenster`: Kennung am Rahmen, Knöpfe und Rolle für Vorleser. */
    format: zeigeFormat,
    /** Ein anderes Gerät derselben Art in diesem Rahmen; seinen Namen stellt `name`. */
    geraet(neu) {
      fenster.dataset.geraetFenster = neu.id;
      if (!artInfo?.untertitel) plakette.title = neu.name;
    },
    /** Neuer Name (Umbenennen im Projekt): Kopf, Griff und Schließen sprechen ihn. */
    name(neu) {
      titel.textContent = neu;
      griff.setAttribute('aria-label', `${neu} verschieben (Pfeiltasten)`);
      schliessen.setAttribute('aria-label', `${neu} schließen`);
    },
    /** Eingeklappt zeigt das Fenster nur seine Kopfzeile. */
    setzeZu(zu) {
      fenster.dataset.zu = zu ? 'ja' : 'nein';
      inhalt.hidden = zu;
      zubehoer.hidden = zu;
      fuss.hidden = zu;
      einklappen.setAttribute('aria-expanded', String(!zu));
      einklappen.setAttribute('aria-label', zu ? 'Aufklappen' : 'Einklappen');
    },
    /** Lage in Pixeln des Fensters (links oben). */
    setzeLage({ x, y }) {
      fenster.style.left = `${Math.round(x)}px`;
      fenster.style.top = `${Math.round(y)}px`;
    },
    setzeEbene(z) {
      fenster.style.zIndex = String(z);
    },
    /** Der volle Ort im Fuß (für Vorleser); schreibt nur bei Änderung. */
    ort(text) {
      if (text === ortText) return;
      ortText = text;
      // Im Lauf bei jedem Schritt: den vorhandenen Textknoten ändern, statt je Schritt einen neuen einzuhängen.
      const k = ortVorleser.firstChild, neu = text ?? '';
      if (neu && k && k.nodeType === 3 && !k.nextSibling) k.data = neu; else ortVorleser.textContent = neu;
    },
    /** Die Musterplakette im Fuß („M1“); leer blendet sie aus. Schreibt nur bei Änderung. */
    muster(marke) {
      const neu = marke ?? '';
      if (neu === musterGezeigt) return;
      musterGezeigt = neu;
      musterText.textContent = neu;
      musterPlakette.hidden = !neu;
      musterPlakette.title = neu ? `Muster ${neu.slice(1)}` : '';
    },
    /**
     * Wessen Klang das Fenster zeigt: `klangLage` aus `geraet-musterklang.js` — `{ art: 'grund'|'muster', nr, eigen,
     * klingtNr }`; null blendet alles aus. Schreibt nur bei Änderung.
     */
    klang(lage) {
      const text = klangText(lage);
      const schluessel = JSON.stringify(text);
      if (schluessel === klangGezeigt) return;
      klangGezeigt = schluessel;
      klangort.hidden = !text.wort;
      klangort.dataset.art = text.art;
      klangort.dataset.eigen = String(text.eigen);
      klangortBild.replaceChildren(...(text.wort ? [symbol(text.art === 'muster' ? 'musterklang' : 'grundklang', 14)] : []));
      klangortWort.textContent = text.wort;
      klangort.title = text.titel;
      klangort.setAttribute('aria-label', text.titel);
      klingt.hidden = !text.klingt;
      klingtWort.textContent = text.klingt;
      klingt.title = text.klingtTitel;
      if (text.klingt) klingt.setAttribute('role', 'status'); else klingt.removeAttribute('role');
      fenster.dataset.klangLive = String(!text.klingt);
    },
    /** Der Schreibstand im Fuß: gesichert, sichert, konflikt oder fehler. */
    schreibstand(zustand) {
      if (zustand === standText) return;
      standText = zustand;
      if (zustand) fenster.dataset.schreibstand = zustand; else delete fenster.dataset.schreibstand;
      stand.dataset.schreibstand = zustand ?? '';
      const sym = SCHREIBSTAND_SYMBOL[zustand];
      standBild.replaceChildren(...(sym ? [symbol(sym, 16)] : []));
      standWort.textContent = SCHREIBSTAND_TEXT[zustand] ?? '';
      stand.title = SCHREIBSTAND_TEXT[zustand] ?? '';
    },
    /** Der Laufpunkt im eingeklappten Kopf (ein Punkt, der nur leuchtet, wenn das Muster läuft). */
    laeuft(an) {
      const neu = an ? 'ja' : 'nein';
      if (kopfLauf.dataset.an !== neu) kopfLauf.dataset.an = neu;
    },
    zerstoere() {
      zugLoesen();
      fenster.remove();
    },
  };
}

/**
 * Die Knöpfe einer Rolle eines Geräts für den Inspektor des Studios: dieselben Knöpfe wie im Fenster (Klang des Instruments, dann Pegel),
 * dieselbe Live-Tafel. Ein Zug im Fenster steht im selben Bild hier, ein Zug hier im Fenster; geschrieben wird über denselben Schreibweg.
 *
 * @param {HTMLElement} huelle Die Ränge der Front: Klangknöpfe 36 px, der Pegel 28 px.
 * @param {{ geraetId: string, rolle: string, katalog: object, schreibweg: object, sende?: Function, groesse?: number, pegelGroesse?: number }} o
 * @returns {{ element: HTMLElement, zerstoere: () => void }}
 */
export function baueInstrumentRegler(huelle, { geraetId, rolle, katalog, schreibweg, sende = () => {}, groesse = 36, pegelGroesse = 28 }) {
  const geraetJetzt = () => schreibweg?.projekt?.()?.extensions?.beatgeraete?.liste?.find((g) => g.id === geraetId) ?? null;
  const geraet = geraetJetzt();
  const box = document.createElement('div');
  box.className = 'gf-knopfreihe gf-instrument-regler';
  box.dataset.geraetRegler = `${geraetId}/${rolle}`;
  huelle.append(box);
  const artInfo = geraet ? geraeteArt(katalog, geraet.art) : null;
  const rolleInfo = artInfo?.rollen?.find((r) => r.rolle === rolle);
  if (!geraet || !rolleInfo) {
    const satz = document.createElement('p');
    satz.className = 'geraet-satz';
    satz.textContent = geraet ? 'Diese Rolle kennt das Gerät nicht.' : 'Dieses Gerät gibt es im Projekt nicht mehr.';
    box.append(satz);
    return { element: box, zerstoere: () => box.remove() };
  }
  const tafel = katalog?.klangarten?.find((k) => k.name === rolleInfo.klangart)?.parameter ?? [];
  const knoepfe = [];
  const neu = (param, rang = groesse, ziel = box) => knoepfe.push(baueKnopf(ziel, { geraet, geraetJetzt: () => geraetJetzt() ?? geraet,
    artInfo, rollen: [rolle], param, schreibweg, sende, groesse: rang, beschriftung: `${rolleInfo.anzeigename} ${param.name}` }));
  if (artInfo?.front === 'lethe') {
    // Lethe: die Knöpfe nach den Abschnitten des Fensters, in seiner Reihenfolge, klein; je Abschnitt ein Kopf mit
    // Symbol in der Abschnittsfarbe und Wort über einer 2-px-Linie. Kein Bild: Das Fenster zeigt sie.
    box.classList.add('gf-instrument-abschnitte');
    const param = (id) => (id === 'pegelDb' ? { ...PEGEL_PARAM } : tafel.find((p) => p.id === id && !Array.isArray(p.stufen)) ?? null);
    for (const a of LETHE_ABSCHNITTE) {
      const gruppe = document.createElement('div');
      gruppe.className = 'gf-instrument-abschnitt';
      gruppe.dataset.farbe = a.farbe;
      gruppe.setAttribute('role', 'group');
      gruppe.setAttribute('aria-label', a.name);
      const kopf = document.createElement('div');
      kopf.className = 'gf-instrument-kopf';
      const wort = document.createElement('span');
      wort.textContent = a.name;
      kopf.append(symbol(a.symbol, 16), wort);
      const reihe = document.createElement('div');
      reihe.className = 'gf-knopfreihe gf-instrument-knoepfe';
      gruppe.append(kopf, reihe);
      box.append(gruppe);
      for (const id of a.regler) {
        const p = param(id);
        if (p) neu(p, pegelGroesse, reihe);
      }
    }
  } else {
    for (const p of tafel.filter((x) => x.sichtbar === 'instrument' && !Array.isArray(x.stufen))) neu(p);
    neu({ ...PEGEL_PARAM }, pegelGroesse);
  }
  const ab = schreibweg?.abonniere?.(() => { for (const k of knoepfe) k.aktualisiere(); });
  return {
    element: box,
    zerstoere() {
      ab?.();
      for (const k of knoepfe) k.zerstoere();
      box.remove();
    },
  };
}
