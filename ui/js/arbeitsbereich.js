/**
 * Pult und Sequenzer auf einer Ebene.
 */

/**
 * Die Taste, wie sie in der Kürzelkarte steht — ausgeschrieben wie „Strg + Komma“
 * am Zahnrad: Ein einzelner Punkt in einem `<kbd>` ist kaum zu sehen.
 */
export const ARBEITSBEREICH_TASTE = 'Strg + Punkt';

/** Dieselbe Taste für `aria-keyshortcuts` (Namen nach UI Events `key`). */
export const ARBEITSBEREICH_ARIA = 'Control+.';

/**
 * Wie viele Bilder der Rückweg die Rollstellung festhält (siehe `zurueckGekehrt`): rund 170 ms bei 60 Hz;
 * danach rollt niemand mehr ungefragt.
 */
const NACHZIEH_BILDER = 10;

/**
 * Ob ein Tastendruck der Wechsel zwischen Pult und Sequenzer ist: Strg (oder
 * Cmd) + Punkt, ohne Alt und ohne Umschalt, und nicht die Wiederholung einer
 * gehaltenen Taste — ein gehaltener Wechsel flackerte sonst zwischen beiden.
 *
 * `code` und nicht `key`: Gemeint ist die Taste rechts neben dem Komma, die
 * Nachbarin von Strg + Komma (Einstellungen). Ohne `code` (ein nachgestelltes
 * Ereignis) zählt das Zeichen.
 *
 * @param {{key?: string, code?: string, ctrlKey?: boolean, metaKey?: boolean,
 * altKey?: boolean, shiftKey?: boolean, repeat?: boolean}|null|undefined} e
 * @returns {boolean}
 */
export function istArbeitsbereichTaste(e) {
  if (!e || e.repeat || e.altKey || e.shiftKey || !(e.ctrlKey || e.metaKey)) return false;
  if (e.code) return e.code === 'Period';
  return e.key === '.';
}

/**
 * Die Kennung im Verlaufseintrag (`history.state.hadesStudio`), dass das Studio über die Kopfleiste offen
 * ist. Ein Neuladen behält den Eintrag und öffnet das Studio dann auf demselben Weg.
 */
export const STUDIO_WEG = 'fest';

/**
 * Die Adresse des Fensters mit offenem (`sampler` = „global“ oder ein Deck) oder geschlossenem (`null`) Studio:
 * Der Parameter `sampler` wird gesetzt oder entfernt, alles andere (weitere Parameter, Anker) bleibt.
 * Ohne Änderung kommt dieselbe Zeichenkette zurück.
 *
 * @param {string} href die jetzige Adresse
 * @param {string|null} sampler „global“, ein Deckkürzel oder `null`
 * @returns {string}
 */
export function studioAdresse(href, sampler) {
  const url = new URL(href);
  const vorher = url.searchParams.get('sampler');
  if (sampler ? vorher === sampler : vorher === null) return href;
  if (sampler) url.searchParams.set('sampler', sampler); else url.searchParams.delete('sampler');
  return url.href;
}

/**
 * Die Kennung `STUDIO_WEG` im Verlaufseintrag setzen oder entfernen; die übrigen Felder bleiben.
 *
 * @param {any} stand `history.state`
 * @param {boolean} offen
 * @returns {object|null}
 */
export function studioStand(stand, offen) {
  const rest = stand && typeof stand === 'object' && !Array.isArray(stand) ? { ...stand } : {};
  delete rest.hadesStudio;
  if (offen) rest.hadesStudio = STUDIO_WEG;
  return Object.keys(rest).length ? rest : null;
}

/**
 * Ob ein Neuladen das Studio auf dem Weg über die Kopfleiste öffnet: Die Adresse nennt den Sequenzer
 * (`?sampler=global` oder ein Deck aus `decks`), und der Verlaufseintrag trägt `STUDIO_WEG`. Eine Adresse allein
 * (Lesezeichen, Link, Probe) geht über den Reiter.
 *
 * @param {string} search `location.search`
 * @param {any} stand `history.state`
 * @param {readonly string[]} decks die Deckkürzel
 * @returns {boolean}
 */
export function studioNachNeuladen(search, stand, decks) {
  const sampler = new URLSearchParams(search).get('sampler');
  return (sampler === 'global' || decks.includes(sampler)) && stand?.hadesStudio === STUDIO_WEG;
}

export const ORT_SCHLUESSEL = 'hades-arbeitsbereich';

/**
 * Ob ein neuer Start der App ins Studio führt. Jeder Parameter und jeder Anker geht vor (`#pult`, ein Einzelfenster, eine
 * Einstellung, eine Übung). Ein Neuladen und der Weg zurück im Verlauf zählen nicht als Start: Dort entscheidet der
 * Verlaufseintrag (`studioNachNeuladen`), sonst spränge F5 im Pult ins Studio, sobald ein zweites Fenster dort steht.
 *
 * @param {{search: string, hash: string, art: string|undefined, gemerkt: string|null}} start `location.search`,
 * `location.hash`, die Art der Navigation (`PerformanceNavigationTiming.type`) und der gemerkte Ort
 * @returns {boolean}
 */
export function studioNachNeustart({ search, hash, art, gemerkt }) {
  return gemerkt === 'sequenzer' && art === 'navigate' && !search && !hash;
}

/**
 * Ob der Fokus an ein Element zurück darf: Es hängt noch im Dokument, hat ein
 * Rechteck, liegt unter keiner stillgelegten Ebene und ist nicht der Körper
 * der Seite selbst — dorthin zurückzukehren hiesse, keinen Fokus zu haben.
 *
 * @param {any} el
 */
function fokusbar(el) {
  if (!el || typeof el.focus !== 'function' || el.isConnected === false) return false;
  if (el.tagName === 'BODY' || el.tagName === 'HTML') return false;
  if (typeof el.getClientRects === 'function' && el.getClientRects().length === 0) return false;
  return !(typeof el.closest === 'function' && el.closest('[inert]'));
}

/**
 * Wie das Pult gerade dasteht: die Rollstellung der Seite und ihrer Rollfenster, dazu das Element mit dem Fokus.
 *
 * @param {{fenster: object, aktiv: () => any, scrollAreas?: () => Iterable<any>}} haken
 */
export function lesePultlage({ fenster, aktiv, scrollAreas = () => [] }) {
  return {
    x: fenster.scrollX ?? 0, y: fenster.scrollY ?? 0, fokus: aktiv() ?? null,
    scrolls: [...scrollAreas()].map(el => ({ el, x: el.scrollLeft, y: el.scrollTop })),
  };
}

/**
 * @param {ReturnType<typeof lesePultlage>} lage
 * @param {{fenster: object, ersatzFokus?: any, naechstesBild?: ((fn: () => void) => void)|null,
 * beiEingabe?: ((fn: () => void) => () => void)|null}} haken wie bei `ruesteArbeitsbereich`
 */
export function stellePultlageHer(lage, { fenster, ersatzFokus = null, naechstesBild = null, beiEingabe = null }) {
  // In der Vollansicht rollt main statt window.
  const rollfenster = lage.scrolls.filter(({ el }) => el.isConnected !== false);
  const herstellen = () => {
    for (const { el, x, y } of rollfenster) { el.scrollLeft = x; el.scrollTop = y; }
    fenster.scrollTo({ left: lage.x, top: lage.y });
  };
  const jetzt = () => [fenster.scrollX ?? 0, fenster.scrollY ?? 0,
    ...rollfenster.flatMap(({ el }) => [el.scrollLeft, el.scrollTop])];
  const soll = [lage.x, lage.y, ...rollfenster.flatMap(({ x, y }) => [x, y])];
  herstellen();
  // Seine volle Höhe hat das Pult oft erst in einem der nächsten Bilder wieder (Bildlaufleiste der Seite,
  // Zoom der Vollansicht, Höhen aus ResizeObservern). Darum hält der Rückweg die Rollstellung
  // NACHZIEH_BILDER Bilder lang fest.
  if (naechstesBild) {
    let rest = NACHZIEH_BILDER, eingegriffen = false;
    const abmelden = beiEingabe?.(() => { eingegriffen = true; }) ?? null;
    const nachziehen = () => {
      if (eingegriffen) { abmelden?.(); return; }
      if (jetzt().some((w, i) => Math.abs(w - soll[i]) > 1)) herstellen();
      if (--rest > 0) naechstesBild(nachziehen); else abmelden?.();
    };
    naechstesBild(nachziehen);
  }
  const ziel = fokusbar(lage.fokus) ? lage.fokus : ersatzFokus;
  ziel?.focus?.({ preventScroll: true });
}

/**
 * Der Wechsel zwischen Pult und Studio über die Kopfleiste.
 *
 * @param {object} haken
 * @param {{offen: () => boolean, oeffnen: (o: {fest: boolean, fokus: boolean}) => void,
 *   verlassen: () => boolean}} haken.studio die Studiofläche (`seq-arbeitsplatz.js`)
 * @param {{scrollX: number, scrollY: number, scrollTo: (o: {left: number, top: number}) => void}} haken.fenster
 * @param {() => any} haken.aktiv was gerade den Fokus hat (`document.activeElement`)
 * @param {() => Iterable<any>} [haken.scrollAreas] Rollfenster des Pults, insbesondere `main` in der Vollansicht
 * @param {any} [haken.ersatzFokus] wohin der Fokus geht, wenn sein Ausgangsort fehlt: der Knopf in der Kopfleiste
 * @param {() => boolean} [haken.gesperrt] eine Ebene liegt darüber (Einstellungsseite, Kürzelkarte) oder das
 *   Fenster gehört einem anderen Panel — dann tut der Wechsel nichts
 * @param {((fn: () => void) => void)|null} [haken.naechstesBild] ruft `fn` im nächsten Bild (`requestAnimationFrame`);
 *   damit zieht der Rückweg die Rollstellung nach, wenn das Pult seine volle Höhe erst dort wieder hat
 * @param {((fn: () => void) => () => void)|null} [haken.beiEingabe] meldet die nächste Eingabe des Menschen (Rad,
 *   Taste, Zeiger, Berührung) und gibt das Abmelden zurück; danach zieht der Rückweg nichts mehr nach
 */
export function ruesteArbeitsbereich({ studio, fenster, aktiv, scrollAreas = () => [], ersatzFokus = null, gesperrt = () => false,
  naechstesBild = null, beiEingabe = null }) {
  /** Wie das Pult beim Betreten aussah — nur für den Weg über die Kopfleiste. */
  let rueckkehr = null;

  /**
   * Öffnet das Studio über die Kopfleiste.
   * @param {ReturnType<typeof lesePultlage>|null} [lage] wie das Pult dastand, bevor der Schnitt darüber lag (`orte.js`)
   */
  function betreten(lage = null) {
    if (gesperrt() || studio.offen()) return false;
    rueckkehr = lage ?? lesePultlage({ fenster, aktiv, scrollAreas });
    studio.oeffnen({ fest: true, fokus: true });
    return true;
  }

  function zurueckGekehrt() {
    const r = rueckkehr;
    rueckkehr = null;
    if (!r) return false;
    stellePultlageHer(r, { fenster, ersatzFokus, naechstesBild, beiEingabe });
    return true;
  }

  /** Strg + Punkt: ins Studio, und aus dem Studio zurück. */
  function umschalten() {
    if (gesperrt()) return false;
    return studio.offen() ? studio.verlassen() : betreten();
  }

  return { betreten, zurueckGekehrt, umschalten, stand: () => (rueckkehr ? { ...rueckkehr } : null) };
}
