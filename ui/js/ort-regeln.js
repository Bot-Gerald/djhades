// Die Regeln der drei Orte, rein: kein DOM, kein Zustand. Hauptseite (`orte.js`) und Schnitt (`schnitt-ort.js`) fragen dieselben.

/** Die Reihenfolge der Reiter und der Tasten Strg + 1, 2, 3. */
export const ORTE = Object.freeze(['pult', 'studio', 'schnitt']);

/** Der Name des Schnittfensters, wenn er allein steht; ein zweiter Ruf holt dasselbe Fenster nach vorn. */
export const SCHNITT_FENSTER = 'hades-schnitt';
/** Dieses Schloss hält der Schnitt im eigenen Fenster, solange es offen ist: So weiß die Hauptseite auch nach F5, wo er steht. */
export const SCHNITT_SCHLOSS = 'hades-schnitt-fenster';
/** Was der Schnitt je Fenster im `sessionStorage` führt (`schnitt-fensterspeicher.js`). Der Rahmen teilt ihn mit der Hauptseite. */
export const SCHNITT_SITZUNG = Object.freeze(['hades-schnitt', 'hades-schnitt-projekt', 'hades-schnitt-projekt-zeit', 'hades-schnitt-rettung-eigen']);

/**
 * Was man sieht, wem die Tasten gehören und wer ruht.
 * @param {{schnittVorn: boolean, studioOffen: boolean}} stand
 */
export function ortLage({ schnittVorn, studioOffen }) {
  const vorn = schnittVorn ? 'schnitt' : studioOffen ? 'studio' : 'pult';
  return { vorn, tasten: vorn, ruht: ORTE.filter((ort) => ort !== vorn) };
}

/** Der Ort zu Strg (oder Cmd) + 1, 2, 3, sonst `null`. Mit Alt oder Umschalt und gehalten ist es keine. `code`: gemeint ist die Taste. */
export function ortDerTaste(e) {
  if (!e || e.repeat || e.altKey || e.shiftKey || !(e.ctrlKey || e.metaKey)) return null;
  const nr = /^(?:Digit|Numpad)([1-3])$/.exec(e.code ?? '')?.[1];
  return nr ? ORTE[nr - 1] : null;
}

/** Ob Strg + Ziffer frei ist. Im Browser wechselt sie die Registerkarte, frei ist sie nur im eigenen Fenster der App. */
export function zifferFrei(fenster) {
  try {
    const oben = fenster.top ?? fenster;
    return !!(oben.chrome?.webview || oben.webkit?.messageHandlers);
  } catch { return false; }
}

/** Liegt der Schnitt vorn, steht `ort=schnitt` in der Adresse, und das Studio darunter geht heraus: F5 lädt, was man sieht. */
export function schnittAdresse(href, vorn) {
  const url = new URL(href), p = url.searchParams;
  if (vorn ? p.get('ort') === 'schnitt' && !p.has('sampler') : !p.has('ort')) return href;
  p.delete('ort');
  if (vorn) { p.delete('sampler'); p.set('ort', 'schnitt'); }
  return url.href;
}

/**
 * Ob diese Seite mit dem Schnitt vorn beginnt. Dieselbe Frage stellt das Skript im Kopf von `index.html` vor dem ersten Bild; dessen
 * Ankündigung verfällt nach sechs Sekunden, darum fragt `index.js` noch einmal.
 * @param {{search: string, hash: string, art: string|undefined, gemerkt: string|null}} start wie bei `studioNachNeustart`
 */
export function schnittBeimLaden({ search, hash, art, gemerkt }) {
  const p = new URLSearchParams(search);
  if (p.has('ort')) return p.get('ort') === 'schnitt' && !p.has('panel') && hash !== '#pult';
  return gemerkt === 'schnitt' && art === 'navigate' && !search && !hash;
}
