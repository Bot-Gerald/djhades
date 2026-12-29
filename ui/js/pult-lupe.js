// Der Zoom im Pult.

/** Die festen Stufen des Seitenzooms von Chrome (und WebView2), als Faktoren. */
export const ZOOM_STUFEN = Object.freeze([0.25, 1 / 3, 0.5, 2 / 3, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4, 5]);

/** Der Schalter „Beim Zoomen anpassen“: `'1'` heisst anpassen, kein Eintrag heisst Lupe. */
export const SCHLUESSEL_ANPASSEN = 'hades-zoom-anpassen';
export const SCHLUESSEL_SYSTEM = 'hades-lupe-system';

/** Wie weit `outerWidth / innerWidth` von einer Stufe abliegen darf (Fensterrahmen: 1,1 bis 1,4 %). */
const FENSTER_TOLERANZ = 0.05;

/**
 * Bis zu dieser Stufe streckt das Pult seine Karten: bis 100 %. Darüber ist das Fenster in
 * CSS-px schmaler, als die Bauform von 100 % braucht: Gestaucht stünden schon bei 110 %
 * Klappentexte abgeschnitten, bei 150 % überdeckten Knöpfe einander. Über 100 % wird darum
 * nichts gestaucht: Die Seite behält die Breite von 100 % und rollt (`reinFaktor`).
 */
export const HALT_BIS = 1;

/** Der Faktor, mit dem das Pult seine Schwellen streckt: die Zoomstufe bis `HALT_BIS`, darüber 1. */
export function haltFaktor(z) {
  return z > 0 && z <= HALT_BIS + 0.001 ? z : 1;
}

/**
 * Der Faktor, um den die Seite über 100 % breiter ist als das Fenster: die Zoomstufe über
 * `HALT_BIS`, sonst 1. Bei 125 % hat das Fenster vier Fünftel der CSS-px von 100 %; die Seite
 * behält die von 100 %, also das 1,25-Fache des Fensters.
 */
export function reinFaktor(z) {
  return z > HALT_BIS + 0.001 ? z : 1;
}

/**
 * Hängt eine Medienabfrage am Fenster statt am Blatt des Pults? Die Einstellungsseite und der
 * Arbeitsplatz des Sequenzers liegen als Schicht über dem Fenster (`position: fixed`) und
 * rollen nicht mit der Seite: Über 100 % haben sie wirklich nur die CSS-px des Fensters, und
 * ihre Abfragen müssen daran messen. Alles andere steht im Blatt und hat über 100 % die Breite
 * von 100 %.
 *
 * @param {string} datei  die Adresse des Stylesheets (oder leer)
 * @param {string} erster der Selektor der ersten Regel in der Abfrage (oder leer)
 */
export function medienAmFenster(datei, erster) {
  return /\/(?:seq-(?:arbeitsplatz|schrittraster|dock|abschnitte)|fahrt-aufnahme|rueckschau-band|orte)\.css/.test(datei) || /^\s*\.einst-/.test(erster);
}

/** Wo die Kacheln dem Fenster folgen: im Raster des Pults. Dieselbe Bedingung wie in `pult-lupe.css`. */
const RASTER = 'body:not([data-einzelfenster]):not([data-layoutmodus="frei"]):not([data-vollansicht])[data-tafelmodus="nebeneinander"]';

/**
 * Die Systemskalierung, die zu `dpr` und einer Zoomstufe gehört — oder `null`, wenn es keine
 * sein kann. `devicePixelRatio` ist Systemskalierung mal Zoom; die Systemskalierung ist ein
 * Vielfaches von 0,25 zwischen 1 und 4. Das sortiert falsche Stufen aus.
 */
export function systemSkala(dpr, stufe) {
  const s = dpr / stufe;
  if (!(s > 0.99 && s < 4.01)) return null;
  const viertel = Math.round(s * 4) / 4;
  return Math.abs(s - viertel) < 0.012 ? viertel : null;
}

/**
 * Der Zoom aus dem Fenster: `outerWidth` bleibt beim Zoomen stehen, `innerWidth` nicht. Unter
 * den Stufen, die zu `dpr` passen, gilt die nächste — aber nur, wenn sie nah genug liegt. Eine
 * offene Seitenleiste oder angedockte Werkzeuge schieben den Quotienten weg; dann sagt diese
 * Funktion lieber nichts.
 *
 * @returns {{z: number, s: number, abstand: number}|null}
 */
export function zoomAusFenster(dpr, innen, aussen) {
  if (!(dpr > 0) || !(innen > 0) || !(aussen > 0)) return null;
  const roh = aussen / innen;
  let best = null;
  for (const k of ZOOM_STUFEN) {
    const s = systemSkala(dpr, k);
    if (s === null) continue;
    const abstand = Math.abs(roh / k - 1);
    if (!best || abstand < best.abstand) best = { z: k, s, abstand };
  }
  return best && best.abstand <= FENSTER_TOLERANZ ? best : null;
}

/** Der Zoom aus einer bekannten Systemskalierung: `dpr / s`, auf eine Stufe gerastet — sonst `null`. */
export function zoomAusSkala(dpr, s) {
  if (!(dpr > 0) || !(s > 0)) return null;
  const roh = dpr / s;
  for (const k of ZOOM_STUFEN) if (Math.abs(roh / k - 1) < 0.01) return k;
  return null;
}

/**
 * Die Zoomstufe der Seite.
 *
 * Die Seite kennt ihren Zoom nicht; sie kennt `devicePixelRatio` (Systemskalierung × Zoom) und
 * das Verhältnis von Fenster zu Inhalt. Drei Regeln, in dieser Reihenfolge:
 *
 * @param {{dpr: number, innen: number, aussen: number, schirm: string}} mess
 * @param {{s: number, schirm: string}|null} [gemerkt]
 * @returns {{z: number, s: number|null, quelle: 'gemerkt'|'fenster'|'unbekannt'}}
 */
export function erkenneZoom(mess, gemerkt = null) {
  const g = gemerkt && gemerkt.schirm === mess.schirm && gemerkt.s > 0 ? gemerkt.s : null;
  const ausG = g === null ? null : zoomAusSkala(mess.dpr, g);
  const f = zoomAusFenster(mess.dpr, mess.innen, mess.aussen);
  if (ausG !== null && !(f && f.s > g + 0.01)) return { z: ausG, s: g, quelle: 'gemerkt' };
  if (f) return { z: f.z, s: f.s, quelle: 'fenster' };
  return { z: 1, s: null, quelle: 'unbekannt' };
}

const MEDIEN_MUSTER = /\((min|max)-(width|height):\s*([0-9.]+)(px|rem|em)\)/g;

/**
 * Rechnet die Längen einer Medienabfrage auf die Lupengröße um: Bei Zoom `z` ist das Fenster
 * in CSS-px `1/z`-mal so gross wie bei 100 %, also muss die Schwelle es auch sein.
 * `original` ist immer der Text aus der Datei.
 */
export function rechneMedienText(original, z) {
  if (!(z > 0) || z === 1) return original;
  return original.replace(MEDIEN_MUSTER, (ganz, grenze, mass, zahl, einheit) =>
    '(' + grenze + '-' + mass + ': ' + (Math.round(Number(zahl) / z * 1000) / 1000) + einheit + ')');
}

/**
 * Schliesst die Lupe an ein Dokument an.
 *
 * @param {Window} fenster
 * @returns {{nachfuehren: () => object, stand: () => object, anpassen: () => boolean, setzeAnpassen: (an: boolean) => object, faktor: () => number, geometrie: (element?: Element|null) => void}}
 */
export function ruesteLupe(fenster) {
  const dokument = fenster.document;
  const wurzel = dokument.documentElement;
  /** Jede Medienabfrage mit Breite oder Höhe, samt ihrem Text aus der Datei und ob sie am Fenster hängt. */
  let medien = null;
  let stand = { modus: 'lupe', z: 1, halt: 1, rein: 1, s: null, quelle: 'unbekannt', medien: 0 };
  let gesetzt = null;

  const lies = (speicher, name) => { try { return speicher.getItem(name); } catch { return null; } };

  function anpassen() {
    return lies(fenster.sessionStorage, SCHLUESSEL_ANPASSEN) === '1' || lies(fenster.localStorage, SCHLUESSEL_ANPASSEN) === '1';
  }

  function gemerkt() {
    try {
      const g = JSON.parse(lies(fenster.localStorage, SCHLUESSEL_SYSTEM) ?? 'null');
      return g && typeof g.s === 'number' && typeof g.schirm === 'string' ? g : null;
    } catch { return null; }
  }

  function messung() {
    return {
      dpr: fenster.devicePixelRatio, innen: fenster.innerWidth, aussen: fenster.outerWidth,
      schirm: fenster.screen.width + 'x' + fenster.screen.height,
    };
  }

  function sammleMedien() {
    medien = [];
    const lauf = (regeln, datei) => {
      for (const r of regeln) {
        if (r instanceof fenster.CSSMediaRule && rechneMedienText(r.media.mediaText, 0.5) !== r.media.mediaText) {
          const erste = r.cssRules && r.cssRules[0];
          medien.push([r, r.media.mediaText, medienAmFenster(datei, (erste && erste.selectorText) || '')]);
        }
        if (r.cssRules) lauf(r.cssRules, datei);
      }
    };
    for (const blatt of dokument.styleSheets) { try { lauf(blatt.cssRules, blatt.href || ''); } catch { /* nicht lesbar: bleibt, wie es ist */ } }
  }

  /**
   * Stellt die Seite auf die Stufe `z`: unter 100 % die gestreckte Bauform, über 100 % die
   * Seite in der Breite von 100 % (nur im Raster des Pults — sonst gilt dort 1), bei 1 nichts.
   * Über 100 % bleiben die Abfragen der Schichten, die am Fenster hängen, wie in der Datei.
   */
  function wende(z) {
    if (z === gesetzt) return;
    gesetzt = z;
    if (z === 1) {
      wurzel.style.removeProperty('--lupe-z');
      delete wurzel.dataset.lupe;
      delete wurzel.dataset.lupeArt;
    } else {
      wurzel.style.setProperty('--lupe-z', String(z));
      wurzel.dataset.lupe = String(Math.round(z * 100));
      wurzel.dataset.lupeArt = z < 1 ? 'raus' : 'rein';
    }
    if (!medien) { if (z === 1) return; sammleMedien(); }
    for (const [regel, original, amFenster] of medien) {
      const soll = z > 1 && amFenster ? original : rechneMedienText(original, z);
      if (regel.media.mediaText !== soll) regel.media.mediaText = soll;
    }
  }

  /** Gilt das Raster des Pults? Nur dort folgen die Kacheln dem Fenster, und nur dort stellt der Zoom etwas. */
  const imRaster = () => dokument.body !== null && dokument.body.matches(RASTER);

  /**
   * Der Umbruchwächter: Reihen, die von selbst umbrechen (`flex-wrap`), brechen unter Zoom um
   * wie bei 100 % — und strecken sich mit ihrer Karte.
   *
   * Eine solche Reihe hat keine Schwelle, die man umrechnen könnte: Sie bricht um, wo die Summe
   * ihrer Kinder die Breite übersteigt, und die Kinder messen an ihrem Text. Unter Zoom `z` ist
   * die Reihe das 1/z-Fache breit, ihr Text nicht — also passte mehr hinein, und ein Knopf
   * rückte eine Reihe hinauf.
   */
  const WACH_ATTRIBUTE = ['hidden', 'open', 'aria-expanded', 'data-ansicht', 'data-offen'];
  /** Je Kachel: was der Wächter hält — Kinder mit gehaltener Basis, Reihen mit gestreckter Fuge. */
  const gehalten = new Map();
  let reihenVon = new WeakMap();
  let reihenSatz = new WeakSet();
  /** Je beobachtetem Element: seine Breite nach dem letzten Lauf. */
  let breiteVon = new WeakMap();
  /** Je Ziel einer Kinderliste: ihr Abdruck (Zahl und Text der Kinder). */
  let abdruckVon = new WeakMap();
  /** Die Beobachter, solange eine Stufe gilt — sonst `null`. */
  let beobachter = null;
  const offen = new Set();
  let offenAlle = false;
  let offenFrisch = false;
  let wacheGeplant = false;
  const zaehler = { laeufe: 0, karten: 0, ms: 0, grund: '', nachgemessen: 0, tafel: 0 };

  const kachelVon = (e) => (e && typeof e.closest === 'function' ? e.closest('.pult > *') : null);
  const haltVon = (kachel) => {
    let g = gehalten.get(kachel);
    if (!g) { g = { basen: [], fugen: [] }; gehalten.set(kachel, g); }
    return g;
  };

  function loese(kachel) {
    const g = gehalten.get(kachel);
    if (!g) return;
    for (const e of g.basen) e.style.removeProperty('flex-basis');
    for (const e of g.fugen) e.style.removeProperty('column-gap');
    gehalten.delete(kachel);
  }

  /** Die Elemente einer Kachel, die umbrechende Reihen sein können — gemerkt, solange die Kachel so breit bleibt. */
  function moeglicheReihen(kachel, breit) {
    const g = reihenVon.get(kachel);
    if (g && Math.abs(g.breit - breit) < 0.5) return g.reihen;
    const reihen = [];
    const pruefe = (e) => {
      const s = fenster.getComputedStyle(e);
      if ((s.display === 'flex' || s.display === 'inline-flex' || s.display === 'none') && s.flexWrap !== 'nowrap' && !s.flexDirection.startsWith('column')) { reihen.push(e); reihenSatz.add(e); }
    };
    pruefe(kachel);
    for (const e of kachel.querySelectorAll('*')) pruefe(e);
    reihenVon.set(kachel, { breit, reihen });
    return reihen;
  }

  function streckeKacheln(kacheln, frisch) {
    const z = stand.halt;
    for (const k of kacheln) loese(k);
    for (const k of [...gehalten.keys()]) if (!k.isConnected) gehalten.delete(k);
    if (z === 1 || !beobachter || !dokument.body.matches(RASTER)) return;
    // Lesen: die Reihen und ihr Mass.
    const reihen = [];
    const moegliche = [];
    for (const k of kacheln) {
      if (!k.isConnected) continue;
      // Jede Kachel wird einmal angemeldet: Wechselt ihre Klasse oder ihr `hidden`, sind alle neu dran.
      if (!beobachter.beobachtet.has(k)) beobachter.seite.observe(k, { attributes: true, attributeOldValue: true, attributeFilter: ['class', 'hidden'] });
      const breit = k.getBoundingClientRect().width;
      if (frisch) reihenVon.delete(k);
      moegliche.push(k);
      for (const e of moeglicheReihen(k, breit)) {
        moegliche.push(e);
        const s = fenster.getComputedStyle(e);
        if (s.display !== 'flex' && s.display !== 'inline-flex') continue;
        const rand = (parseFloat(s.paddingLeft) || 0) + (parseFloat(s.paddingRight) || 0) + (parseFloat(s.borderLeftWidth) || 0) + (parseFloat(s.borderRightWidth) || 0);
        const innen = e.getBoundingClientRect().width - rand;
        const bei100 = breit * z - (breit - innen);
        const mal = breit > 0 && innen >= 0.85 * breit && bei100 > 1 ? innen / bei100 : 1 / z;
        reihen.push({ e, fuge: parseFloat(s.columnGap) || 0, innen, rand, mal, k });
      }
    }
    // Die Kinder einer Reihe sind ihre Flex-Kinder — auch die hinter einer Hülle mit
    // `display: contents` (das Tempo-Band macht so Zahl und Knöpfe zu Kindern seiner Zeile).
    // Bleiben die ungestreckt, während ihre Nachbarn wachsen, schrumpft die Reserve, mit der
    // die Reihe bei 100 % umbricht.
    const kinder = [];
    const sammle = (eltern, r) => {
      for (const kind of eltern.children) {
        const s = fenster.getComputedStyle(kind);
        if (s.display === 'contents') { sammle(kind, r); continue; }
        // Ein verstecktes Kind wird beobachtet: Erscheint es, braucht es seine Basis.
        if (s.display === 'none') { moegliche.push(kind); continue; }
        if (s.flexBasis === '0px' || s.flexBasis.includes('%')) continue;
        kinder.push({ kind, r });
      }
    };
    for (const r of reihen) sammle(r.e, r);
    // Schreiben, dann lesen: jedes Kind in seiner eigenen Breite.
    for (const { kind } of kinder) { kind.style.flexGrow = '0'; kind.style.flexShrink = '0'; }
    const breiten = kinder.map(({ kind }) => kind.getBoundingClientRect().width);
    // Schreiben: Basen und Fugen.
    const held = [];
    kinder.forEach(({ kind, r }, i) => {
      kind.style.removeProperty('flex-grow'); kind.style.removeProperty('flex-shrink');
      // Ein Kind, das seine Zeile allein füllt, misst an der Reihe selbst: Es bleibt, wie es ist.
      held[i] = breiten[i] > 0.5 && breiten[i] < r.innen * 0.98;
      if (held[i]) { kind.style.flexBasis = (Math.round(breiten[i] * r.mal * 100) / 100) + 'px'; haltVon(r.k).basen.push(kind); }
    });
    for (const r of reihen) {
      if (r.fuge > 0) { r.e.style.columnGap = (Math.round(r.fuge * r.mal * 100) / 100) + 'px'; haltVon(r.k).fugen.push(r.e); }
    }
    // Die zweite Runde: eine Reihe in einem gehaltenen Kind. Der Ausgang des Kanalzugs
    // (`.kanalzug-aus`) ist ein Kind der Reihe `.kanalzug-mitte`, und in ihm steht wieder eine
    // Reihe: Pegelzahl, Faderstellung und CLIP (`.kanalzug-aus-werte`, im Kompaktprofil
    // umbrechend).
    const danach = reihen.map((r) => r.e.getBoundingClientRect().width - r.rand);
    const nachgemessen = new Set();
    reihen.forEach((r, i) => {
      if (!(r.innen > 1) || Math.abs(danach[i] - r.innen) <= 0.5) return;
      const mal = danach[i] / r.innen;
      if (Math.abs(mal / r.mal - 1) <= 0.01) return;
      r.mal = mal;
      nachgemessen.add(r);
    });
    if (nachgemessen.size) {
      kinder.forEach(({ kind, r }, i) => { if (held[i] && nachgemessen.has(r)) kind.style.flexBasis = (Math.round(breiten[i] * r.mal * 100) / 100) + 'px'; });
      for (const r of nachgemessen) if (r.fuge > 0) r.e.style.columnGap = (Math.round(r.fuge * r.mal * 100) / 100) + 'px';
    }
    zaehler.nachgemessen = nachgemessen.size;
    // Lesen: Was jetzt gilt, ist der Stand, gegen den der Grössenbeobachter vergleicht.
    for (const e of moegliche) {
      breiteVon.set(e, e.getBoundingClientRect().width);
      if (!beobachter.beobachtet.has(e)) { beobachter.beobachtet.add(e); beobachter.groesse.observe(e); }
    }
  }

  /**
   * Die Trackliste der Bibliothek streckt ihre Spalten mit.
   *
   * Die Liste ist eine CSS-Tabelle (`.bib-tabelle`): Jede Spalte ist so breit wie ihr Inhalt, die
   * letzte („In Deck“) nimmt den Rest.
   *
   * Eine Tabellenspalte hat keine Schwelle und keine Basis, an der man drehen könnte; sie misst
   * an ihrem Inhalt.
   */
  const tafelGehalten = new Set();
  let tafelWache = null;
  let tafelGeplant = false;
  let tafelBreite = -1;
  let tafelAbdruck = '';

  /** Die Tabelle, an der gerade `--lupe-tafel` und `--lupe-knopf` stehen — oder `null`. */
  let tafelGestellt = null;

  function loeseTafel() {
    for (const e of tafelGehalten) e.style.removeProperty('min-width');
    tafelGehalten.clear();
    if (tafelGestellt) { tafelGestellt.style.removeProperty('--lupe-tafel'); tafelGestellt.style.removeProperty('--lupe-knopf'); tafelGestellt = null; }
  }

  function streckeTafel() {
    loeseTafel();
    const z = stand.halt;
    if (z === 1 || !tafelWache || !dokument.body.matches(RASTER)) return;
    const tabelle = tafelWache.tabelle;
    const kopf = tabelle.isConnected ? tabelle.querySelector('.bib-kopf') : null;
    if (!kopf) return;
    // Lesen: die Zellen des Kopfs — auch die hinter `display: contents` (BPM, Tonart, Dauer).
    const zellen = [];
    const sammle = (eltern) => {
      for (const kind of eltern.children) {
        const anzeige = fenster.getComputedStyle(kind).display;
        if (anzeige === 'contents') sammle(kind); else if (anzeige === 'table-cell') zellen.push(kind);
      }
    };
    sammle(kopf);
    const breit = tabelle.getBoundingClientRect().width;
    tafelBreite = breit;
    if (zellen.length < 2 || !(breit > 1)) return;
    const tafel = tabelle.closest('.tafel');
    const aussen = tafel ? tafel.getBoundingClientRect().width : breit;
    const bei100 = breit - aussen * (1 - z);
    const mal = bei100 > 0.3 * breit ? breit / bei100 : 1 / z;
    const breiten = zellen.map((e) => e.getBoundingClientRect().width);
    // Die letzte Spalte trägt die Knöpfe „→ A“, „→ B“ …. Nicht je Knopf ein Stil — bei tausend
    // Titeln wären das sechzehntausend —, sondern zwei Werte an der Tabelle; die Regel dazu steht in
    // `pult-lupe.css`.
    let knopf = 0;
    const erste = tabelle.querySelector('.bib-track .bib-knoepfe');
    if (erste) {
      const knoepfe = [...erste.querySelectorAll('.knopf')].map((k) => k.getBoundingClientRect().width).filter((b) => b > 0.5);
      if (knoepfe.length) knopf = knoepfe.reduce((s, b) => s + b, 0) / knoepfe.length;
    }
    // Schreiben: jede Spalte bis auf die letzte, dann die zwei Werte für die Knöpfe.
    for (let i = 0; i < zellen.length - 1; i++) {
      if (!(breiten[i] > 0.5)) continue;
      zellen[i].style.minWidth = (Math.round(breiten[i] * mal * 100) / 100) + 'px';
      tafelGehalten.add(zellen[i]);
    }
    tabelle.style.setProperty('--lupe-tafel', String(Math.round(mal * 10000) / 10000));
    if (knopf > 0.5) tabelle.style.setProperty('--lupe-knopf', (Math.round(knopf * mal * 100) / 100) + 'px');
    tafelGestellt = tabelle;
    zaehler.tafel += 1;
  }

  function planeTafel() {
    if (!tafelWache || tafelGeplant) return;
    tafelGeplant = true;
    fenster.requestAnimationFrame(() => { tafelGeplant = false; streckeTafel(); });
  }

  const listenAbdruck = (liste) => (liste ? liste.childElementCount + '|' + liste.textContent.length : '');

  /** Stellt die Wache der Trackliste auf oder zieht sie ein — im selben Zug wie die des Pults. */
  function richteTafelWache(soll) {
    const tabelle = soll ? dokument.querySelector('.bib-tabelle') : null;
    if (!tabelle) {
      if (tafelWache) { tafelWache.groesse.disconnect(); tafelWache.baum.disconnect(); tafelWache = null; }
      loeseTafel();
      tafelBreite = -1; tafelAbdruck = '';
      return;
    }
    if (!tafelWache) {
      const liste = tabelle.querySelector('.bib-liste');
      const groesse = new fenster.ResizeObserver((eintraege) => {
        const kasten = eintraege[0].borderBoxSize && eintraege[0].borderBoxSize[0];
        const breit = kasten ? kasten.inlineSize : eintraege[0].contentRect.width;
        if (Math.abs(breit - tafelBreite) >= 0.6) planeTafel();
      });
      groesse.observe(tabelle);
      const baum = new fenster.MutationObserver(() => {
        const abdruck = listenAbdruck(liste);
        if (abdruck === tafelAbdruck) return;
        tafelAbdruck = abdruck;
        planeTafel();
      });
      if (liste) baum.observe(liste, { childList: true });
      tafelWache = { tabelle, groesse, baum };
      tafelAbdruck = listenAbdruck(liste);
    }
    planeTafel();
  }

  /**
   * Plant einen Lauf für das nächste Bild: für eine Kachel, oder (ohne) für alle. Mehrere
   * Auslöser in einem Bild ergeben einen Lauf.
   */
  function plane(kachel, grund, frisch = false) {
    if (!beobachter) return;
    if (kachel) offen.add(kachel); else offenAlle = true;
    if (frisch) offenFrisch = true;
    zaehler.grund = grund;
    if (wacheGeplant) return;
    wacheGeplant = true;
    fenster.requestAnimationFrame(() => {
      wacheGeplant = false;
      if (!beobachter) { offen.clear(); offenAlle = false; offenFrisch = false; return; }
      const kacheln = offenAlle ? [...beobachter.pult.children] : [...offen];
      const frischJetzt = offenFrisch;
      offen.clear(); offenAlle = false; offenFrisch = false;
      const t0 = fenster.performance.now();
      streckeKacheln(kacheln, frischJetzt);
      zaehler.laeufe += 1; zaehler.karten += kacheln.length; zaehler.ms = fenster.performance.now() - t0;
    });
  }

  /** Ein Element meldet: Hier kann sich die Geometrie geändert haben. Ohne Element: überall. */
  function geometrie(element = null) {
    const kachel = kachelVon(element);
    plane(element && !kachel ? null : kachel, 'gemeldet');
  }

  function beiGroesse(liste) {
    for (const eintrag of liste) {
      const e = eintrag.target;
      const kasten = eintrag.borderBoxSize && eintrag.borderBoxSize[0];
      const breit = kasten ? kasten.inlineSize : eintrag.contentRect.width;
      const alt = breiteVon.get(e);
      if (alt !== undefined && Math.abs(alt - breit) < 0.6) continue;
      breiteVon.set(e, breit);
      // Verschwunden: Es gibt nichts zu halten. Erschienen oder anders breit: seine Kachel neu.
      if (breit < 0.5) continue;
      plane(kachelVon(e), 'Breite ' + (e.id ? '#' + e.id : e.className || e.localName));
    }
  }

  /**
   * Kann ein Wechsel von `hidden` an diesem Element eine Reihe berühren? Nur wenn es in einer
   * liegt und sein Elternteil gerade einen Kasten hat.
   *
   * Die Stereoprüfung des Masters etwa blendet ihre drei `meter` mit jedem Schlag ein und aus
   * (`stereo-pruefung.js` — ohne Messwert kein Balken), viermal in der Sekunde, in einer
   * zugeklappten Klappe.
   */
  function beruehrtReihe(e) {
    const eltern = e.parentElement;
    if (!eltern) return false;
    let inReihe = false;
    for (let v = eltern; v && v !== beobachter.pult; v = v.parentElement) {
      if (reihenSatz.has(v)) { inReihe = true; break; }
    }
    if (!inReihe) return false;
    return typeof eltern.checkVisibility !== 'function' || eltern.checkVisibility();
  }

  function beiBaum(liste) {
    for (const m of liste) {
      const ziel = m.target;
      if (m.type === 'attributes') {
        // `el.hidden = true` an einem versteckten Element ist ein Eintrag, aber keine Änderung.
        if (m.oldValue === ziel.getAttribute(m.attributeName)) continue;
        // Eine Kachel selbst erscheint oder verschwindet (ein Panel ein oder aus): alle neu. Die
        // Nachbarn müssen dabei nicht breiter werden.
        if (ziel.parentElement === beobachter.pult) { plane(null, m.attributeName + ' Kachel ' + (ziel.id ? '#' + ziel.id : ziel.localName)); continue; }
        if (m.attributeName === 'hidden' && !beruehrtReihe(ziel)) continue;
        plane(kachelVon(ziel), m.attributeName + ' ' + (ziel.id ? '#' + ziel.id : ziel.className || ziel.localName));
        continue;
      }
      let elemente = false;
      for (const k of m.addedNodes) if (k.nodeType === 1) { elemente = true; break; }
      if (!elemente) for (const k of m.removedNodes) if (k.nodeType === 1) { elemente = true; break; }
      // Nur Text: die laufende Zeit, eine Zahl. Wer damit eine Reihe breiter macht, ruft `geometrie`.
      if (!elemente) continue;
      if (ziel === beobachter.pult) { plane(null, 'Kacheln', true); continue; }
      const text = ziel.textContent;
      const abdruck = ziel.childElementCount + '|' + (text.length <= 400 ? text : text.length);
      if (abdruckVon.get(ziel) === abdruck) continue;
      abdruckVon.set(ziel, abdruck);
      const kachel = kachelVon(ziel);
      if (kachel) reihenVon.delete(kachel);
      plane(kachel, 'Kinder ' + (ziel.id ? '#' + ziel.id : ziel.className || ziel.localName));
    }
  }

  /**
   * Die Seite und die Kacheln selbst: ein `data-`Feld des `body` (Layoutmodus, Tafelmodus,
   * Vollansicht, Zonen) oder Klasse und `hidden` einer Kachel. Ein ausgeblendetes Panel trägt
   * im Raster nur die Klasse `panel-aus` (`panels.js`), und seine Nachbarn werden dabei nicht
   * breiter.
   */
  function beiSeite(liste) {
    for (const m of liste) {
      const amBody = m.target === dokument.body;
      if (amBody && (m.attributeName === 'class' || m.attributeName === 'style')) continue;
      if (m.oldValue === m.target.getAttribute(m.attributeName)) continue;
      plane(null, (amBody ? 'body ' : 'Kachel ' + (m.target.id ? '#' + m.target.id + ' ' : '')) + m.attributeName);
    }
  }

  /**
   * Stellt die Wache auf, wenn eine Stufe gilt, und zieht sie ein, wenn keine gilt (100 %,
   * darüber, Modus „anpassen“). Mit Wache: ein Lauf über alle Kacheln, frisch gesucht.
   */
  function richteWache() {
    const pult = dokument.querySelector('.pult');
    const soll = stand.halt !== 1 && pult !== null && typeof fenster.ResizeObserver === 'function' && typeof fenster.MutationObserver === 'function';
    richteTafelWache(soll);
    if (!soll) {
      if (beobachter) { beobachter.groesse.disconnect(); beobachter.baum.disconnect(); beobachter.seite.disconnect(); beobachter = null; }
      for (const k of [...gehalten.keys()]) loese(k);
      reihenVon = new WeakMap(); reihenSatz = new WeakSet(); breiteVon = new WeakMap(); abdruckVon = new WeakMap();
      return;
    }
    if (!beobachter) {
      const groesse = new fenster.ResizeObserver(beiGroesse);
      const baum = new fenster.MutationObserver(beiBaum);
      baum.observe(pult, { childList: true, subtree: true, attributes: true, attributeOldValue: true, attributeFilter: WACH_ATTRIBUTE });
      const seite = new fenster.MutationObserver(beiSeite);
      seite.observe(dokument.body, { attributes: true, attributeOldValue: true });
      beobachter = { pult, groesse, baum, seite, beobachtet: new WeakSet() };
    }
    plane(null, 'Stufe oder Fenster', true);
  }

  /** Liest Modus und Zoom neu und stellt die Seite danach. Bei jedem `resize`, und wenn der Schalter fällt. */
  function nachfuehren() {
    if (anpassen()) {
      wende(1);
      stand = { modus: 'anpassen', z: 1, halt: 1, rein: 1, s: null, quelle: 'anpassen', medien: medien ? medien.length : 0 };
      richteWache();
      return stand;
    }
    const alt = gemerkt();
    const e = erkenneZoom(messung(), alt);
    if (e.quelle === 'fenster' && !(alt && alt.s === e.s && alt.schirm === messung().schirm)) {
      try { fenster.localStorage.setItem(SCHLUESSEL_SYSTEM, JSON.stringify({ s: e.s, schirm: messung().schirm })); } catch { /* dann eben nur für diesen Lauf */ }
    }
    const halt = haltFaktor(e.z);
    // Über 100 % nur im Raster des Pults: Frei schwebend, im eigenen Fenster, in der Vollansicht und im
    // Tafelmodus Reiter folgt das Blatt nicht dem Fenster — dort stellt der Zoom nichts.
    const rein = imRaster() ? reinFaktor(e.z) : 1;
    wende(halt !== 1 ? halt : rein);
    stand = { modus: 'lupe', z: e.z, halt, rein, s: e.s, quelle: e.quelle, medien: medien ? medien.length : 0 };
    richteWache();
    return stand;
  }

  // Der Modus der Seite wechselt ohne `resize` (frei schwebend, Vollansicht, Reiter): Über 100 %
  // hängt daran, ob die Seite die Breite von 100 % behält. `index.js` setzt diese Felder beim
  // Aufbau — vor dem ersten `ordneDecks` fragt `faktor()` darum selbst nach (siehe dort).
  if (typeof fenster.MutationObserver === 'function') {
    const horche = () => {
      const meldeRaster = () => {
        const raster = imRaster();
        if (wurzel.hasAttribute('data-pult-raster') !== raster) wurzel.toggleAttribute('data-pult-raster', raster);
        if (stand.modus === 'lupe' && stand.z > HALT_BIS + 0.001) nachfuehren();
      };
      new fenster.MutationObserver(meldeRaster)
        .observe(dokument.body, { attributes: true, attributeFilter: ['data-einzelfenster', 'data-layoutmodus', 'data-vollansicht', 'data-tafelmodus'] });
      meldeRaster();
    };
    if (dokument.body) horche(); else dokument.addEventListener('DOMContentLoaded', horche);
  }

  /** Der Schalter der Einstellungsseite. Er gilt sofort und nimmt eine Festlegung des Tabs zurück. */
  function setzeAnpassen(an) {
    try {
      if (an) fenster.localStorage.setItem(SCHLUESSEL_ANPASSEN, '1');
      else fenster.localStorage.removeItem(SCHLUESSEL_ANPASSEN);
      fenster.sessionStorage.removeItem(SCHLUESSEL_ANPASSEN);
    } catch { /* privater Modus: dann gilt die Vorgabe */ }
    return nachfuehren();
  }

  // In der Erfassungsphase: Dieser Hörer läuft vor jedem anderen `resize`-Hörer des Pults —
  // sie rechnen dann schon mit der Breite, die nach dem Zoomschritt gilt.
  fenster.addEventListener('resize', nachfuehren, { capture: true });
  nachfuehren();
  // Beim Laden kann `outerWidth` noch 0 sein (im fensterlosen Chrome).
  if (stand.quelle === 'unbekannt' && !(fenster.outerWidth > 0)) {
    let versuche = 0;
    const warte = () => {
      if (fenster.outerWidth > 0 || ++versuche > 120) { nachfuehren(); return; }
      fenster.requestAnimationFrame(warte);
    };
    fenster.requestAnimationFrame(warte);
  }

  /**
   * Der Faktor, mit dem eine gemessene Breite des Pults zur Breite von 100 % wird.
   *
   * Die Seite füllt bei jeder Stufe das Fenster: Unter Zoom `z` ist sie in CSS-px das `1/z`-Fache breit,
   * also gilt `z` — solange das Pult seine Bauform hält (`haltFaktor`). Bei 100 % und im Modus „anpassen“
   * ist nichts umzurechnen: Dann gilt 1.
   *
   * @param {boolean} [wirdRaster] gilt gleich das Raster des Pults, auch wenn der `body` es noch nicht sagt?
   */
  const faktor = (wirdRaster = false) => {
    if (stand.modus !== 'lupe') return 1;
    if (stand.z > HALT_BIS + 0.001) {
      const raster = imRaster();
      if ((stand.rein !== 1) !== raster) nachfuehren();
      if (!raster && wirdRaster && dokument.body !== null && !dokument.body.hasAttribute('data-tafelmodus')) return stand.z;
    }
    return stand.halt;
  };
  // Die Decks baut `index.js` erst nach diesem Modul: Sobald das Dokument steht, bekommt das
  // Pult seine Wache.
  if (dokument.readyState === 'loading') dokument.addEventListener('DOMContentLoaded', richteWache);

  /** Der Stand samt dem, was der Wächter zählt (`wache`). */
  const standMitWache = () => ({
    ...stand,
    wache: { wacht: beobachter !== null, laeufe: zaehler.laeufe, karten: zaehler.karten, ms: Math.round(zaehler.ms * 10) / 10, grund: zaehler.grund, nachgemessen: zaehler.nachgemessen, gehalten: [...gehalten.values()].reduce((n, g) => n + g.basen.length, 0), tafelLaeufe: zaehler.tafel, tafelSpalten: tafelGehalten.size },
  });

  return { nachfuehren, stand: standMitWache, anpassen, setzeAnpassen, faktor, geometrie };
}

/** Die Lupe dieses Dokuments. Ohne Browser (im Modelltest) gibt es keine. */
export const lupe = typeof window !== 'undefined' && window.document ? ruesteLupe(window) : null;
