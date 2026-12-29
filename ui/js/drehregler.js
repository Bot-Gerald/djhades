// Drehregler auf Grundlage eines <input type="range">.
//
// Das Feld bleibt die Quelle der Wahrheit: index.js liest und setzt .value, hängt
// an input und dblclick und schaltet .disabled.

import { anteilZuWert, formatiere, liesEingabe, mittenAnteil, rastWert, runde, stufenVon, wertZuAnteil } from './geraet-katalog.js';
import { drehstrich } from './leichte-anzeige.js';
import { FEIN, erstelleRadweg, stelltMitRad } from './rad-regel.js';
import { oeffneZahlfeld } from './zahlfeld.js';

/** Der Text eines Werts: die eigene Schreibweise des Parameters (`schreibe`, etwa eine Lage als Frequenz) oder seine Zahl. */
const schreibe = (p, w) => p.schreibe?.(w) ?? formatiere(p, w);

/** Senkrechter Ziehweg in Pixeln für den vollen Regelbereich. */
const WEG = 180;

/**
 * Breite der Mittelrast, als Anteil des Regelbereichs.
 *
 * Ein Prozent von 0…1000 sind zehn Schritte, das sind am EQ 0,1 dB. Wer die
 * Mitte sucht, trifft sie damit; wer daneben will, hält Alt.
 */
const RAST = 0.01;

/** Rastpunkte des Mausrads über den vollen Regelbereich. */
const RASTUNG = 50;

/**
 * Setzt den Wert auf dem Feld und meldet ihn als `input`.
 *
 * Gerundet auf `step`, begrenzt auf min/max — und nur, wenn sich wirklich
 * etwas ändert. Das Feld bleibt die Quelle der Wahrheit: index.js hört auf
 * `input` und weiss nicht, ob die Hand gezogen oder gedreht hat.
 *
 * @param {HTMLInputElement} regler
 * @param {number} wert
 */
function setzeWert(regler, wert) {
  const min = Number(regler.min);
  const max = Number(regler.max);
  const schritt = Number(regler.step) || 1;
  const gerundet = Math.round(wert / schritt) * schritt;
  const neu = String(Math.min(max, Math.max(min, gerundet)));
  if (neu === regler.value) return;
  regler.value = neu;
  regler.dispatchEvent(new Event('input', { bubbles: true }));
}

/**
 * Gibt einem Regelfeld — Drehknopf wie Fader — das Mausrad.
 *
 * Der Zuhörer hängt am Feld, nicht am Fenster. Damit ist „nur wenn der Zeiger über
 * dem Regler steht" keine Abfrage, die man vergessen könnte, sondern die Bauform:
 * Ein `wheel` erreicht das Feld nur dort.
 *
 * @param {HTMLInputElement|null} regler
 */
export function ruesteRad(regler) {
  if (!regler) return;
  const radweg = erstelleRadweg();
  regler.addEventListener(
    'wheel',
    (e) => {
      // Über einem gesperrten Feld gehört das Rad der Fläche darunter —
      // deshalb hier zurück, vor dem `preventDefault`.
      if (regler.disabled) return;
      // Ein waagerechtes Rad stellt nichts: `deltaY === 0` als Abwärts zu
      // lesen wäre ein Wert, der sich beim Seitwärtsrollen ändert. Nur
      // Umschalt macht aus dem senkrechten Rad selbst ein waagerechtes.
      if (e.deltaY === 0 && !e.shiftKey) return;

      // Ein Streifer ist keine Bedienhandlung.
      //
      // Am Touchpad erzeugt schon ein Wischen mit zwei Fingern eine Folge von
      // `wheel`-Ereignissen mit kleinen Deltas und Trägheit — und wer über eine
      // Reglerbank rollt, um die Seite zu bewegen, verstellte dabei jeden Regler, den
      // der Zeiger streifte.
      if (!stelltMitRad(e)) return;

      // Auch wenn der Weg noch für keinen Schritt reicht: Sonst vergrösserte
      // der Browser die Seite.
      e.preventDefault();
      // Ein Touchpad schickt viele kleine Räder, sie zählen gesammelt.
      const schritte = radweg(e);
      if (!schritte) return;
      const spanne = Number(regler.max) - Number(regler.min);
      const schritt = Number(regler.step) || 1;
      const weite = Math.max(schritt, (spanne / RASTUNG) * (e.shiftKey ? FEIN : 1));
      setzeWert(regler, Number(regler.value) + schritte * weite);
    },
    { passive: false },
  );
}

/**
 * Rüstet ein Regler-Feld mit Drehregler-Verhalten aus.
 *
 * Die Ereignisse hängen am Feld, nicht an der Hülle. Damit das Feld sie überhaupt
 * bekommt, muss es im Stylesheet über dem Knopfkörper liegen — `::after` ist das
 * letzte Kind der Hülle und fängt sonst jeden Klick für sie ab.
 *
 * @param {HTMLInputElement|null} regler
 * @param {KnopfOptionen} [optionen]
 */
export function ruesteDrehregler(regler, optionen) {
  if (!regler) return;
  if (optionen) return ruesteGeraeteKnopf(regler, optionen);
  const huelle = regler.parentElement;
  let ziehtMit = -1;
  let startY = 0;
  let startWert = 0;
  /** Siehe `pointermove`. */
  let fein = false;

  /** @param {number} wert */
  const setze = (wert) => setzeWert(regler, wert);

  /**
   * Beendet den Zug. Mehrfach zu rufen ist ungefährlich — nach dem ersten Mal
   * passt keine Zeiger-Nummer mehr.
   * @param {{pointerId: number}} e
   */
  const loslassen = (e) => {
    if (e.pointerId !== ziehtMit) return;
    ziehtMit = -1;
    fein = false;
    window.removeEventListener('pointerup', loslassen);
    window.removeEventListener('pointercancel', loslassen);
    if (huelle) {
      delete huelle.dataset.zieht;
      huelle.style.removeProperty('--start-anteil');
    }
    if (regler.hasPointerCapture(e.pointerId)) regler.releasePointerCapture(e.pointerId);
  };

  regler.addEventListener('pointerdown', (e) => {
    if (regler.disabled || e.button !== 0) return;
    // Ein zweiter Zeiger (Finger, Stift) darf den laufenden Zug nicht
    // übernehmen: Er überschriebe Startpunkt und Startwert, während der
    // erste noch fängt.
    if (ziehtMit !== -1) return;
    // Ohne das springt die native Kappe an den Zeiger, und der Wert macht
    // beim blossen Anfassen einen Satz.
    e.preventDefault();
    ziehtMit = e.pointerId;
    startY = e.clientY;
    startWert = Number(regler.value);
    fein = e.shiftKey;
    // Am Fenster, nicht am Feld: So zählt auch ein Loslassen ausserhalb des Knopfes.
    // Angemeldet wird erst hier und in `loslassen` wieder abgemeldet.
    window.addEventListener('pointerup', loslassen);
    window.addEventListener('pointercancel', loslassen);
    regler.setPointerCapture(e.pointerId);
    if (huelle) {
      const spanne = Number(regler.max) - Number(regler.min);
      huelle.style.setProperty('--start-anteil', String(spanne > 0 ? (startWert - Number(regler.min)) / spanne : 0));
      huelle.dataset.zieht = 'true';
    }
    regler.focus();
  });

  regler.addEventListener('pointermove', (e) => {
    if (e.pointerId !== ziehtMit) return;

    // Ohne Taste kein Zug. Wurde die Taste ausserhalb des Fensters losgelassen, kommt
    // hier nie ein `pointerup` an, und der Zug bliebe offen.
    if (e.buttons === 0 && e.pointerType === 'mouse') {
      loslassen(e);
      return;
    }

    // Die Umschalttaste ändert den Massstab, nicht den Wert.
    if (e.shiftKey !== fein) {
      fein = e.shiftKey;
      startY = e.clientY;
      startWert = Number(regler.value);
    }

    const spanne = Number(regler.max) - Number(regler.min);
    let wert = startWert + ((startY - e.clientY) / WEG) * spanne * (fein ? FEIN : 1);

    // Die Mittelrast. Alle fünf Drehregler — Trim, die drei EQ-Bänder und der Filter —
    // haben ihre neutrale Stellung genau in der arithmetischen Mitte ihres Feldes;
    // deshalb braucht die Rast keine zweite Zahl im HTML, die mit der ersten
    // auseinanderlaufen könnte.
    const mitte = (Number(regler.min) + Number(regler.max)) / 2;
    if (!e.altKey && Math.abs(wert - mitte) <= spanne * RAST) wert = mitte;

    setze(wert);
  });

  // Bei Berührung reicht das `preventDefault` am `pointerdown` nicht.
  //
  // Darunter liegt weiter ein `input[type="range"]`, und der reagiert auf das
  // Touch-Ereignis, das von einem abgewehrten Zeigerereignis unberührt bleibt.
  regler.addEventListener(
    'touchstart',
    (e) => {
      if (!regler.disabled) e.preventDefault();
    },
    { passive: false },
  );

  // Nimmt die Maschine das Fangen von sich aus weg, ist der Zug vorbei.
  regler.addEventListener('lostpointercapture', loslassen);
}

/**
 * Schreibt den Anteil 0…1 in die Hülle, damit das Aussehen dem Wert folgt.
 * Wird aus der einen Zeichenschleife aufgerufen, nicht aus einer eigenen.
 *
 * @param {Iterable<HTMLElement>} huellen
 */
/**
 * Welcher Regler in welcher Hülle steckt — einmal gesucht, dann gemerkt.
 *
 * Die Zuordnung ändert sich nie: Der Regler ist beim Bau der Hülle ihr Kind und
 * bleibt es.
 *
 * Eine `WeakMap` und kein Feld am Element: Verschwindet die Hülle aus dem DOM,
 * verschwindet ihr Eintrag von selbst.
 *
 * @type {WeakMap<HTMLElement, HTMLInputElement>}
 */
const reglerJeHuelle = new WeakMap();

export function zeichneDrehregler(huellen) {
  for (const huelle of huellen) {
    let regler = reglerJeHuelle.get(huelle);
    // `contains` ist die Kontrolle zum Gedächtnis. Ohne diese Zeile hinge die Anzeige
    // an einem Element, das niemand mehr sieht.
    if (!regler || !huelle.contains(regler)) {
      regler = /** @type {HTMLInputElement|null} */ (
        huelle.querySelector('input[type="range"]')
      );
      if (regler) reglerJeHuelle.set(huelle, regler);
    }
    if (!regler) continue;
    const min = Number(regler.min);
    const max = Number(regler.max);
    const anteil = max > min ? (Number(regler.value) - min) / (max - min) : 0;
    // Nur schreiben, wenn sich etwas geändert hat: sonst kostet jedes Bild
    // ein Neuberechnen des conic-gradient.
    if (huelle.dataset.anteil === String(anteil)) continue;
    huelle.dataset.anteil = String(anteil);
    huelle.style.setProperty('--anteil', String(anteil));
  }
}

// ── Der Knopf eines Katalogparameters

/** Ruhe nach dem letzten Radstoss, nach der eine Radserie als ein Schritt endet. */
const RAD_RUHE_MS = 400;

/** Wie lange ein Hinweis („auf 12 000 Hz begrenzt“) unter dem Knopf steht. */
const HINWEIS_MS = 2500;

/** Auflösung des Feldes: Es trägt die Stellung 0…1000, der Wert selbst steht im Knopf. */
const STELLUNGEN = 1000;

/**
 * Ab welcher Bewegung (Anteil des Wegs) Ring und Zeiger einer Fahrt folgen: ein Vierhundertstel sind 0,7° und am Rand
 * eines 34-px-Knopfs ein Fünftel Pixel. Ein Knopf mit langsamer Fahrt schreibt so nicht in jedem Bild.
 */
const RING_STUFE = 1 / 400;

/**
 * So oft wechseln unter der Hand die kleine Zahl am Knopf und die Stellung seines Felds; Ring, Strich und die große Zahl darüber folgen in
 * jedem Bild. Jeder neue Text im Baum und jede neue Stellung kosten eine Layoutrunde, im Studio 3 bis 4 ms.
 */
const ZAHL_MS = 120;

const klemme01 = (t) => (t < 0 ? 0 : t > 1 ? 1 : t);

/**
 * Regler → Griff: Das Menü am Regler findet so Wert, Vorgabe und Eingabe unter dem Zeiger, ohne dass eine Front etwas
 * dafür tun muss. Ein Drehknopf trägt sich selbst ein.
 */
const griffe = new WeakMap();
export const knopfGriff = (regler) => griffe.get(regler) ?? null;
/**
 * Ein Regler, der kein Drehknopf ist (Fader, Zelle, Band, Rackpegel), bekommt dasselbe Menü. Sein Griff kann, was das Menü
 * braucht: `parameter.name`, `wert()`, `vorgabe()`, `text(w)`, `zahl()`, `lies(text)`, `tippe(text)`, `zurVorgabe()`,
 * `sage(satz)`.
 */
export const meldeGriff = (element, griff) => { griffe.set(element, griff); };

/**
 * @typedef {object} KnopfOptionen
 * @property {object} parameter Katalogeintrag `{ id, name, einheit, min, max, vorgabe, kurve, mitte, stufen, fein }`
 * @property {number} [wert] Anfangswert; ohne: die Vorgabe des Parameters
 * @property {number} [vorgabe] Wert des gewählten Presets (Doppelklick, Entf); ohne: die Vorgabe des Parameters
 * @property {string} [farbe] Name eines Farbtokens ohne `--` (`stimme-kick`); färbt den Bogen
 * @property {HTMLElement} [anzeige] eigene Wertanzeige; ohne: ein Knopf `.dreh-wert` direkt hinter der Hülle
 * @property {(wert: number) => void} [beiZug] höchstens einmal je Bild, während sich der Wert ändert
 * @property {(wert: number, vorher: number) => void} [beiEnde] genau einmal je Zug, Radserie, Tastendruck, Eingabe
 * @property {(wert: number) => void} [beiAbbruch] genau einmal, wenn eine Handlung ohne `beiEnde` endet (Abbruch oder
 *   Loslassen ohne Änderung), mit dem Wert, der danach steht — damit ein Live-Zug schliesst
 * @property {(satz: string) => void} [beiHinweis] Begrenzungen und Lesefehler der Eingabe als Satz
 */

/**
 * Was eine Taste am Knopf tut: Pfeile ±1/100 der Stellung, mit Umschalt ±1/1000; Bild ↑/↓ ±1/10; Pos1/Ende
 * an die Grenzen; Entf auf den Presetwert; Enter öffnet die Eingabe. Sonst null — die Taste gehört dann
 * nicht dem Knopf.
 *
 * @param {string} taste `KeyboardEvent.key`
 * @param {boolean} umschalt
 * @returns {{ art: 'schritt', weite: number } | { art: 'anfang' | 'ende' | 'vorgabe' | 'eingabe' } | null}
 */
export function knopfTaste(taste, umschalt) {
  const fein = umschalt ? 0.001 : 0.01;
  switch (taste) {
    case 'ArrowUp':
    case 'ArrowRight':
      return { art: 'schritt', weite: fein };
    case 'ArrowDown':
    case 'ArrowLeft':
      return { art: 'schritt', weite: -fein };
    case 'PageUp':
      return { art: 'schritt', weite: 0.1 };
    case 'PageDown':
      return { art: 'schritt', weite: -0.1 };
    case 'Home':
      return { art: 'anfang' };
    case 'End':
      return { art: 'ende' };
    case 'Delete':
      return { art: 'vorgabe' };
    case 'Enter':
      return { art: 'eingabe' };
    default:
      return null;
  }
}

/**
 * Die Mittelrast eines Katalogknopfes: nur bei `parameter.mitte`, auf die Stellung des Wertes (bei einer
 * Log-Kurve liegt ×1 nicht in der Mitte des Weges), ein Prozent breit; Alt hebt sie auf. Ein Regler mit `rasten` (die Zähne von
 * Empusa) steht immer auf einem seiner Rastpunkte, mit Umschalt oder Alt frei dazwischen.
 *
 * @param {number} anteil Stellung 0…1
 * @param {object} parameter
 * @param {boolean} alt
 * @param {boolean} [fein] Umschalt
 * @returns {number}
 */
export function rasteAnteil(anteil, parameter, alt, fein = false) {
  if (parameter.rasten) return alt || fein ? anteil : wertZuAnteil(parameter, rastWert(parameter, anteilZuWert(parameter, anteil)));
  const mitte = mittenAnteil(parameter);
  if (mitte === null || alt) return anteil;
  return Math.abs(anteil - mitte) <= RAST ? mitte : anteil;
}

/**
 * Die Stellung nach einem senkrechten Zug: 180 px sind der ganze Bereich, mit Umschalt ein Zehntel.
 *
 * @param {number} startAnteil
 * @param {number} startY
 * @param {number} y
 * @param {boolean} fein
 * @returns {number}
 */
export function zugAnteil(startAnteil, startY, y, fein) {
  return klemme01(startAnteil + ((startY - y) / WEG) * (fein ? FEIN : 1));
}

/**
 * Ein Schritt um `weite` (Anteil der Stellung) von `wert` aus. Ändert die Rundung auf `fein` nichts — am
 * unteren Ende einer Log-Kurve ist 1/1000 des Weges weniger als ein Hertz —, geht es um einen Rasterschritt
 * weiter; bei Stufen ist ein Schritt eine Stufe, bei `rasten` geht er zum nächsten Rastpunkt, mit Umschalt (`fein`) frei.
 *
 * @param {object} p
 * @param {number} wert
 * @param {number} weite
 * @param {boolean} [fein]
 * @returns {number}
 */
export function schrittWert(p, wert, weite, fein = false) {
  if (weite === 0) return wert;
  if (p.rasten && !fein) {
    const weiter = weite > 0 ? p.rasten.filter((r) => r > wert) : p.rasten.filter((r) => r < wert).reverse();
    return weiter[Math.min(weiter.length, Math.max(1, Math.round(Math.abs(weite) * RASTUNG))) - 1] ?? wert;
  }
  const stufen = stufenVon(p);
  if (stufen) {
    const i = Math.round(wertZuAnteil(p, wert) * (stufen.length - 1)) + Math.sign(weite);
    return stufen[Math.max(0, Math.min(stufen.length - 1, i))].wert;
  }
  const neu = runde(p, anteilZuWert(p, wertZuAnteil(p, wert) + weite));
  if (neu !== wert || !(p.fein > 0)) return neu;
  return runde(p, wert + Math.sign(weite) * p.fein);
}

/**
 * Wo der Zugwert steht: über dem Knopf mittig, waagerecht in den Rahmen geklemmt; passt er oben nicht in den Rahmen,
 * liegt er auf dem Knopf (senkrecht mittig, ebenfalls geklemmt). Rein, ohne DOM: Der Rahmen ist das Fenster,
 * geschnitten mit jedem Vorfahren, der seinen Inhalt abschneidet (`sichtbarerRahmen`).
 *
 * @param {{ links: number, oben: number, breite: number, hoehe: number }} knopf Rechteck der Hülle
 * @param {{ breite: number, hoehe: number }} wert Grösse des Zugwerts
 * @param {{ links: number, oben: number, rechts: number, unten: number }} rahmen sichtbarer Bereich
 * @param {number} [abstand] Luft zum Knopf und zum Rahmen
 * @returns {{ x: number, y: number, lage: 'oben' | 'auf' }} linke obere Ecke, relativ zur Hülle
 */
export function zugwertLage(knopf, wert, rahmen, abstand = 4) {
  const klemme = (v, min, max) => (max < min ? (min + max) / 2 : Math.min(max, Math.max(min, v)));
  const x = klemme(knopf.links + (knopf.breite - wert.breite) / 2, rahmen.links + abstand, rahmen.rechts - abstand - wert.breite);
  const oben = knopf.oben - abstand - wert.hoehe;
  if (oben >= rahmen.oben + abstand) return { x: x - knopf.links, y: oben - knopf.oben, lage: 'oben' };
  const y = klemme(knopf.oben + (knopf.hoehe - wert.hoehe) / 2, rahmen.oben + abstand, rahmen.unten - abstand - wert.hoehe);
  return { x: x - knopf.links, y: y - knopf.oben, lage: 'auf' };
}

/** Das Fenster, geschnitten mit jedem Vorfahren von `el` (ab `el` selbst), dessen `overflow` nicht `visible` ist. */
function sichtbarerRahmen(el) {
  const win = el.ownerDocument.defaultView;
  const r = { links: 0, oben: 0, rechts: win.innerWidth, unten: win.innerHeight };
  for (let v = el; v && v !== el.ownerDocument.body; v = v.parentElement) {
    const s = win.getComputedStyle(v);
    if (s.overflowX === 'visible' && s.overflowY === 'visible') continue;
    const q = v.getBoundingClientRect();
    r.links = Math.max(r.links, q.left);
    r.oben = Math.max(r.oben, q.top);
    r.rechts = Math.min(r.rechts, q.right);
    r.unten = Math.min(r.unten, q.bottom);
  }
  return r;
}

/**
 * Rüstet ein `<input type="range">` in einer `.dreh`-Hülle als Regler eines Katalogparameters.
 *
 * Der Wert steht im Knopf, nicht im Feld. Das Feld trägt nur die Stellung 0…1000 für Fokus, Tastatur und
 * `aria-valuetext`; so bleibt ein getippter Wert wie 210 Hz genau, obwohl er auf keiner Stellung liegt.
 *
 * @param {HTMLInputElement} regler
 * @param {KnopfOptionen} o
 */
function ruesteGeraeteKnopf(regler, o) {
  const p = o.parameter;
  const huelle = regler.parentElement;
  const doc = regler.ownerDocument;
  const win = doc.defaultView;
  // Hörer, die so lange leben wie der Knopf. Die Hörer eines Zuges haben ihren eigenen.
  const dauer = new AbortController();
  const nurSolange = { signal: dauer.signal };

  let wert = runde(p, Number.isFinite(o.wert) ? o.wert : p.vorgabe);
  let vorgabe = runde(p, Number.isFinite(o.vorgabe) ? o.vorgabe : p.vorgabe);
  /** Ein Wert von aussen, der auf das Ende der laufenden Handlung wartet. */
  let fremd = null;

  regler.min = '0';
  regler.max = String(STELLUNGEN);
  regler.step = '1';
  if (!regler.hasAttribute('aria-label') && !regler.hasAttribute('aria-labelledby')) regler.setAttribute('aria-label', p.name);
  huelle.classList.add('dreh-geraet');
  const mitte = mittenAnteil(p);
  if (mitte !== null) {
    huelle.classList.add('dreh-mitte');
    huelle.style.setProperty('--mitte-anteil', String(mitte));
  }
  if (o.farbe) huelle.style.setProperty('--fuell', `var(--${o.farbe})`);

  const eigeneAnzeige = !o.anzeige;
  const anzeige = o.anzeige || doc.createElement('button');
  if (eigeneAnzeige) {
    anzeige.type = 'button';
    anzeige.className = 'dreh-wert';
    // Nicht in der Tab-Folge: Enter auf dem Knopf öffnet dieselbe Eingabe, ein zweiter Halt je Regler wäre doppelt.
    anzeige.tabIndex = -1;
    huelle.after(anzeige);
  }
  anzeige.setAttribute('aria-label', `${p.name}: Wert eingeben`);

  const hinweisFeld = doc.createElement('span');
  hinweisFeld.className = 'dreh-hinweis';
  hinweisFeld.setAttribute('role', 'status');
  huelle.append(hinweisFeld);
  let hinweisUhr = 0;
  const hinweis = (satz) => {
    o.beiHinweis?.(satz);
    // Ein Hinweis zur Zeit: Der eines Nachbarknopfes, der noch steht, ginge sonst unter diesen.
    for (const anderer of doc.querySelectorAll('.dreh-hinweis')) if (anderer !== hinweisFeld) anderer.textContent = '';
    hinweisFeld.textContent = satz;
    // Unter dem Knopf mittig, aber nie über die Kante seines Fensters (Gerätefenster, sonst die Seite):
    // einmal beim Zeigen gemessen, nicht je Bild.
    hinweisFeld.style.removeProperty('--hinweis-versatz');
    const r = hinweisFeld.getBoundingClientRect();
    const fenster = huelle.closest('[role="dialog"]')?.getBoundingClientRect();
    const links = (fenster?.left ?? 0) + 4;
    const rechts = (fenster?.right ?? doc.documentElement.clientWidth) - 4;
    const versatz = r.left < links ? links - r.left : r.right > rechts ? rechts - r.right : 0;
    if (versatz) hinweisFeld.style.setProperty('--hinweis-versatz', `${Math.round(versatz)}px`);
    win.clearTimeout(hinweisUhr);
    hinweisUhr = win.setTimeout(() => {
      hinweisFeld.textContent = '';
    }, HINWEIS_MS);
  };

  // Der Zugwert: gross über dem Knopf, solange eine Handlung läuft (Zug, Rad, Taste) — dort, wo Hand und Zeiger die
  // Anzeige darunter nicht verdecken. Eigene Ebene, nimmt keinen Platz, fängt keinen Zeiger.
  /** @type {HTMLSpanElement | null} */
  let zugwert = null;
  /** Beim Beginn einer Handlung: zeigen, einmal messen und klemmen (nicht je Bild). */
  const zeigeZugwert = () => {
    zugwert = doc.createElement('span');
    zugwert.className = 'dreh-zugwert';
    zugwert.setAttribute('aria-hidden', 'true');
    zugwert.textContent = schreibe(p, wert);
    huelle.append(zugwert);
    huelle.style.setProperty('--start-anteil', String(wertZuAnteil(p, wert)));
    huelle.dataset.handelt = 'ja';
    // Ein Strich, den eben noch eine Fahrt malte, bekommt die Farbe der Hand.
    strichBild?.lass();
    const k = huelle.getBoundingClientRect();
    const z = zugwert.getBoundingClientRect();
    // Ein Seitenzoom misst im Bild anders als im Stil: Die Lage wird in Stil-Pixeln der Hülle geschrieben.
    const massstab = huelle.offsetWidth > 0 ? k.width / huelle.offsetWidth : 1;
    const l = zugwertLage({ links: k.left, oben: k.top, breite: k.width, hoehe: k.height },
      { breite: z.width, hoehe: z.height }, sichtbarerRahmen(huelle));
    zugwert.style.setProperty('--zugwert-x', `${Math.round(l.x / massstab)}px`);
    zugwert.style.setProperty('--zugwert-y', `${Math.round(l.y / massstab)}px`);
    zugwert.dataset.lage = l.lage;
  };
  /** Der Strich des Knopfs, solange ihn eine Hand oder eine Fahrt dreht; den Ring malt immer das Stylesheet. */
  const strich = huelle.querySelector?.('.zeiger') ?? null, strichBild = strich ? drehstrich(strich) : null;
  /** Am Ende oder Abbruch der Handlung. */
  const nimmZugwert = () => {
    strichBild?.lass();
    delete huelle.dataset.handelt;
    huelle.style.removeProperty('--start-anteil');
    zugwert?.remove();
    zugwert = null;
  };

  /** Ruhewert mit Bedeutung: gedämpft, solange der Wert dem Presetwert gleicht, sonst kräftig. */
  const markiereVorgabe = () => {
    const g = wert === vorgabe ? 'nein' : 'ja';
    if (anzeige.dataset.geaendert !== g) anzeige.dataset.geaendert = g;
  };

  /**
   * Der Anteil, den Ring und Zeiger zeigen, und der Wert, dessen Zahl dasteht: Eine Fahrt im Lauf bewegt den Ring je
   * Bild, die Zahl nur im Zahlentakt.
   */
  let ringStand = NaN;
  let zahlStand = NaN;
  /** Ob gerade eine Fahrt den Knopf dreht (`setze` mit `faehrt`). */
  let unterFahrt = false;

  /**
   * Schreibt Wert, Stellung und Text. Ohne `zahl` nur Ring und Zeiger: Sie kosten ein Neumalen, Text und Feld
   * dagegen je eine Layoutrunde.
   */
  const zeige = (w, zahl = true) => {
    const t = wertZuAnteil(p, w), dreht = handlung !== null || unterFahrt;
    if (!dreht) strichBild?.lass();
    if (zahl ? ringStand !== t : !(Math.abs(t - ringStand) < RING_STUFE)) {
      ringStand = t;
      const a = String(t);
      huelle.dataset.anteil = a;
      huelle.style.setProperty('--anteil', a);
      if (dreht) strichBild?.setze(t);
    }
    if (!zahl) return;
    zahlStand = w;
    const text = schreibe(p, w);
    if (anzeige.textContent !== text) anzeige.textContent = text;
    if (zugwert && zugwert.textContent !== text) zugwert.textContent = text;
    markiereVorgabe();
    if (regler.getAttribute('aria-valuetext') !== text) regler.setAttribute('aria-valuetext', text);
    const stellung = String(Math.round(t * STELLUNGEN));
    if (regler.value !== stellung) regler.value = stellung;
  };

  let zahlUhr = 0, zahlZeit = 0;
  /** Unter der Hand und unter einer Fahrt: die kleine Zahl im Takt, alles andere sofort. */
  const zeigeImZug = (w) => {
    const jetzt = performance.now();
    if (jetzt - zahlZeit >= ZAHL_MS) { zahlZeit = jetzt; zeige(w); return; }
    zeige(w, false);
    const text = schreibe(p, w);
    if (zugwert && zugwert.textContent !== text) zugwert.textContent = text;
    zahlUhr ||= win.setTimeout(() => { zahlUhr = 0; if (handlung || unterFahrt) { zahlZeit = performance.now(); zeige(wert); } }, ZAHL_MS);
  };
  /** Nach der Handlung steht überall derselbe Wert. */
  const zahlNachholen = () => { win.clearTimeout(zahlUhr); zahlUhr = 0; if (zahlStand !== wert || ringStand !== wertZuAnteil(p, wert)) zeige(wert); };

  // ── beiZug: höchstens einmal je Bild ──
  let zugBild = 0;
  let zugWert = null;
  const meldeZug = (w) => {
    zugWert = w;
    if (zugBild) return;
    zugBild = win.requestAnimationFrame(() => {
      zugBild = 0;
      const x = zugWert;
      zugWert = null;
      if (x !== null) o.beiZug?.(x);
    });
  };
  const zugVerwerfen = () => {
    if (zugBild) win.cancelAnimationFrame(zugBild);
    zugBild = 0;
    zugWert = null;
  };
  const zugNachholen = () => {
    const x = zugWert;
    zugVerwerfen();
    if (x !== null) o.beiZug?.(x);
  };

  // ── Handlung ──
  /** @type {{ art: string, vorher: number, gemeldet: boolean } | null} */
  let handlung = null;
  const beginne = (art) => {
    if (handlung && handlung.art !== art) beende();
    if (!handlung) {
      // Eine Fahrt liess die Zahl hinter dem Zeiger: Die Hand beginnt an dem Wert, den man hört.
      if (zahlStand !== wert) zeige(wert);
      handlung = { art, vorher: wert, gemeldet: false };
      zeigeZugwert();
    }
  };
  const stelle = (w) => {
    const neu = runde(p, w);
    if (neu === wert) return;
    wert = neu;
    if (handlung) zeigeImZug(neu); else zeige(neu);
    if (handlung) handlung.gemeldet = true;
    meldeZug(neu);
  };
  const fremdNachholen = () => {
    if (fremd === null) return;
    const f = fremd;
    fremd = null;
    if (f !== wert) {
      wert = f;
      zeige(f);
    }
  };
  /** Übernehmen: genau ein `beiEnde`, wenn sich etwas geändert hat. Der eigene Wert schlägt den wartenden fremden. */
  function beende() {
    if (!handlung) return;
    const h = handlung;
    handlung = null;
    nimmZugwert();
    zahlNachholen();
    zugNachholen();
    fremd = null;
    if (wert !== h.vorher) o.beiEnde?.(wert, h.vorher);
    else o.beiAbbruch?.(wert);
  }
  function verwirf() {
    if (!handlung) return;
    const h = handlung;
    handlung = null;
    nimmZugwert();
    zugVerwerfen();
    const ziel = fremd ?? h.vorher;
    fremd = null;
    wert = ziel;
    zahlNachholen();
    if (h.gemeldet) o.beiZug?.(ziel);
    o.beiAbbruch?.(wert);
  }

  /** Ein Wert ohne Weg dorthin (Doppelklick, getippte Zahl): eine Handlung, ein Schritt. */
  const inEinem = (art, w) => { beginne(art); stelle(w); beende(); };

  for (const n of ['keydown', 'blur']) regler.addEventListener(n, () => { delete huelle.dataset.maus; });

  // ── Ziehen ──
  /** @type {{ id: number, startY: number, startT: number, t: number, fein: boolean, ac: AbortController } | null} */
  let zug = null;
  const zugEnde = (uebernehmen) => {
    if (!zug) return;
    const z = zug;
    zug = null;
    z.ac.abort();
    delete huelle.dataset.zieht;
    if (regler.isConnected && regler.hasPointerCapture(z.id)) regler.releasePointerCapture(z.id);
    if (uebernehmen && regler.isConnected) beende();
    else verwirf();
  };

  regler.addEventListener(
    'pointerdown',
    (e) => {
      if (regler.disabled || e.button !== 0 || zug) return;
      e.preventDefault();
      win.getSelection?.()?.removeAllRanges();
      feld?.schliesse();
      beginne('zug');
      const t = wertZuAnteil(p, wert);
      const ac = new AbortController();
      zug = { id: e.pointerId, startY: e.clientY, startT: t, t, fein: e.shiftKey, ac };
      const s = { signal: ac.signal };
      win.addEventListener('pointerup', (ev) => {
        if (zug && ev.pointerId === zug.id) zugEnde(true);
      }, s);
      win.addEventListener('pointercancel', (ev) => {
        if (zug && ev.pointerId === zug.id) zugEnde(false);
      }, s);
      win.addEventListener('blur', () => zugEnde(false), s);
      win.addEventListener('pagehide', () => zugEnde(false), s);
      // Ein entfernter Knopf verliert das Fangen am Dokument, nicht an sich selbst.
      doc.addEventListener('lostpointercapture', (ev) => {
        if (zug && ev.pointerId === zug.id && !regler.isConnected) zugEnde(false);
      }, s);
      // Escape bricht den Zug ab und sonst nichts: Das Fenster darüber bleibt offen.
      win.addEventListener('keydown', (ev) => {
        if (ev.key !== 'Escape') return;
        ev.preventDefault();
        ev.stopPropagation();
        zugEnde(false);
      }, { signal: ac.signal, capture: true });
      regler.setPointerCapture(e.pointerId);
      huelle.dataset.zieht = 'true';
      // Den Fokus setzt hier das Skript; der Browser hält das für die Tastatur und zöge einen Ring um den gegriffenen Knopf.
      huelle.dataset.maus = 'ja';
      win.setTimeout(() => {
        if (regler.isConnected) regler.focus({ preventScroll: true });
      }, 0);
    },
    nurSolange,
  );

  regler.addEventListener(
    'pointermove',
    (e) => {
      if (!zug || e.pointerId !== zug.id) return;
      // Losgelassen ausserhalb des Fensters: Es kommt kein pointerup, also endet der Zug hier (wie im Pult).
      if (e.buttons === 0 && e.pointerType === 'mouse') {
        zugEnde(true);
        return;
      }
      // Umschalt ändert den Massstab ab hier, nicht rückwirkend (siehe ruesteDrehregler).
      if (e.shiftKey !== zug.fein) {
        zug.fein = e.shiftKey;
        zug.startY = e.clientY;
        zug.startT = p.rasten ? wertZuAnteil(p, wert) : zug.t;
      }
      zug.t = zugAnteil(zug.startT, zug.startY, e.clientY, zug.fein);
      stelle(anteilZuWert(p, rasteAnteil(zug.t, p, e.altKey, zug.fein)));
    },
    nurSolange,
  );

  regler.addEventListener(
    'lostpointercapture',
    (e) => {
      if (zug && e.pointerId === zug.id) zugEnde(false);
    },
    nurSolange,
  );

  // Berührung: wie im Pult das native Stellen des Feldes abwehren (siehe ruesteDrehregler).
  regler.addEventListener(
    'touchstart',
    (e) => {
      if (!regler.disabled) e.preventDefault();
    },
    { signal: dauer.signal, passive: false },
  );

  // ── Rad: nur mit Strg oder mitten im Zug; eine Serie bis 400 ms Ruhe ist ein Schritt
  let radUhr = 0;
  const radweg = erstelleRadweg();
  const radRuht = () => {
    win.clearTimeout(radUhr);
    radUhr = win.setTimeout(() => {
      radUhr = 0;
      if (handlung?.art === 'rad') beende();
    }, RAD_RUHE_MS);
  };
  regler.addEventListener(
    'wheel',
    (e) => {
      if (regler.disabled || !stelltMitRad(e)) return;
      // Chrome macht aus Umschalt+Rad ein waagerechtes Rad; die Feinstufe soll trotzdem wirken.
      if (e.deltaY === 0 && !(e.shiftKey && e.deltaX !== 0)) return;
      // Auch wenn der Weg noch für keinen Schritt reicht: Sonst vergrößerte der Browser die Seite.
      e.preventDefault();
      if (zug) return;
      // Die Handlung beginnt erst mit dem ersten ganzen Schritt; ein Streifer am Touchpad ist keine.
      const schritte = radweg(e);
      if (schritte) {
        feld?.schliesse();
        beginne('rad');
        stelle(schrittWert(p, wert, (schritte * (e.shiftKey ? FEIN : 1)) / RASTUNG, e.shiftKey));
      }
      if (handlung?.art === 'rad') radRuht();
    },
    { signal: dauer.signal, passive: false },
  );

  // ── Tasten: ein Druck mit seinen Wiederholungen ist ein Schritt, er endet beim Loslassen ──
  regler.addEventListener(
    'keydown',
    (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const a = knopfTaste(e.key, e.shiftKey);
      if (!a) return;
      e.preventDefault();
      if (regler.disabled || zug) return;
      if (a.art === 'eingabe') {
        if (!e.repeat) oeffneEingabe();
        return;
      }
      beginne('taste');
      if (a.art === 'schritt') stelle(schrittWert(p, wert, a.weite, e.shiftKey));
      else if (a.art === 'anfang') stelle(anteilZuWert(p, 0));
      else if (a.art === 'ende') stelle(anteilZuWert(p, 1));
      else stelle(vorgabe);
    },
    nurSolange,
  );
  regler.addEventListener('keyup', () => {
    if (handlung?.art === 'taste') beende();
  }, nurSolange);
  regler.addEventListener('blur', () => {
    if (handlung?.art === 'taste') beende();
  }, nurSolange);

  // ── Doppelklick: zurück auf den Presetwert ──
  regler.addEventListener(
    'dblclick',
    (e) => {
      if (regler.disabled) return;
      e.preventDefault();
      inEinem('taste', vorgabe);
    },
    nurSolange,
  );

  // ── Zahl eingeben: an Ort und Stelle, gleiche Breite wie die Anzeige (`zahlfeld.js`) ──
  /** Ein Regler, der sich anders schreibt als rechnet (`wort`: Hz am Filter der Spur), liest es auch selbst (`lies`). */
  const liesText = (text) => p.lies?.(text) ?? liesEingabe(p, text);
  const textVon = (w) => schreibe(p, w);
  /** @type {{ schliesse: () => void } | null} */
  let feld = null;
  function oeffneEingabe() {
    if (feld || regler.disabled) return;
    if (handlung) beende();
    feld = oeffneZahlfeld(anzeige, {
      klasse: 'dreh-wert dreh-eingabe', name: `${p.name}: Wert eingeben`, stand: formatiere(p, wert), lies: liesText, text: textVon, sage: hinweis,
      nimm(w, satz) {
        inEinem('eingabe', w);
        if (satz) hinweis(satz);
      },
      zu(fokusZurueck) {
        feld = null;
        if (fokusZurueck && regler.isConnected) regler.focus({ preventScroll: true });
        if (!handlung) fremdNachholen();
      },
    });
  }
  anzeige.addEventListener('click', () => {
    if (!regler.disabled) oeffneEingabe();
  }, nurSolange);

  zeige(wert);

  const griff = {
    parameter: p,
    /** Schreibt den Wert neu, wenn sein Wort an etwas anderem hängt (die Art des Filters). */
    frische: () => zeige(wert),
    /** Der Text eines Werts, wie ihn der Knopf schreibt; `zahl` ist der jetzige, wie ihn `lies` zurückliest. */
    text: textVon,
    zahl: () => formatiere(p, wert),
    lies: liesText,
    sage: hinweis,
    vorgabe: () => vorgabe,
    /** Eine getippte Zahl: gelesen wie die Eingabe am Knopf, `{ ok, satz }`. Der Satz einer Begrenzung steht am Knopf. */
    tippe(text) {
      const r = liesText(text);
      if (!r.ok || regler.disabled || zug) return r;
      feld?.schliesse();
      inEinem('eingabe', r.wert);
      if (r.satz) hinweis(r.satz);
      return r;
    },
    /** Zurück auf den Presetwert, wie der Doppelklick. */
    zurVorgabe() {
      if (regler.disabled || zug) return;
      feld?.schliesse();
      inEinem('taste', vorgabe);
    },
    /**
     * Ein Wert von aussen (Projekt, andere Sitzung, Rückgängig). Während einer Handlung wartet er auf ihr Ende. Mit `zahl:
     * false` (eine Fahrt zwischen zwei Zahlentakten) folgen nur Ring und Zeiger, die Zahl holt der nächste Ruf nach.
     */
    setze(w, { vonAussen = true, faehrt = false, zahl = faehrt ? null : true } = {}) {
      const neu = runde(p, w);
      if (vonAussen && (handlung || feld)) {
        fremd = neu;
        return;
      }
      if (unterFahrt && !faehrt) strichBild?.lass();
      unterFahrt = faehrt;
      if (neu === wert && !p.wort && (!zahl || zahlStand === neu)) return;
      wert = neu;
      if (zahl === null) zeigeImZug(neu); else zeige(neu, zahl);
    },
    /** Der Presetwert für Doppelklick und Entf (Wechsel des Presets). */
    setzeVorgabe(w) {
      vorgabe = runde(p, w);
      markiereVorgabe();
    },
    /** Sperrt mit Grund oder gibt frei (null). Eine laufende Handlung wird verworfen. */
    sperre(grund) {
      if (grund) {
        zugEnde(false);
        feld?.schliesse();
        win.clearTimeout(radUhr);
        verwirf();
        huelle.dataset.sperrgrund = grund;
      } else delete huelle.dataset.sperrgrund;
      regler.disabled = !!grund;
      if (anzeige instanceof win.HTMLButtonElement) anzeige.disabled = !!grund;
    },
    /** Der Wert, den der Knopf gerade zeigt. */
    wert: () => wert,
    /**
     * Beendet eine laufende Handlung von aussen wie ein Loslassen: `beiEnde` genau einmal, wenn sich etwas geändert
     * hat, sonst `beiAbbruch`. Ein Zeigerzug gibt seinen Zeiger frei; was die Hand danach noch zieht, bewegt den Knopf
     * erst nach einem neuen Griff. Eine offene Zahleneingabe bleibt offen.
     */
    beendeHandlung() {
      if (zug) { zugEnde(true); return; }
      if (handlung && !feld) { win.clearTimeout(radUhr); beende(); }
    },
    /**
     * Tut nichts, solange die Hand am Knopf selbst ist.
     */
    fuehre(w) {
      if (zug || feld || regler.disabled) return;
      beginne('fuehren');
      stelle(w);
    },
    fuehrenVerwerfen() {
      if (handlung?.art === 'fuehren') verwirf();
    },
    zerstoere() {
      zugEnde(false);
      feld?.schliesse();
      win.clearTimeout(radUhr);
      win.clearTimeout(hinweisUhr);
      verwirf();
      win.clearTimeout(zahlUhr);
      strichBild?.lass();
      dauer.abort();
      hinweisFeld.remove();
      nimmZugwert();
      griffe.delete(regler);
      if (eigeneAnzeige) anzeige.remove();
    },
  };
  griffe.set(regler, griff);
  return griff;
}
