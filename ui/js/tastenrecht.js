/**
 * Wem gehört eine Taste im Studio? Die eine Stelle dafür.
 *
 * Ein Drehknopf ist ein `input` vom Typ `range`, und er nimmt sich bei jedem Mausgriff den Fokus
 * (`drehregler.js`).
 */

/** `input`-Arten, in die niemand tippt. */
const KEIN_TEXT = new Set(['range', 'checkbox', 'radio', 'button', 'submit', 'reset', 'image', 'color', 'file']);
/** Hier ist ein Buchstabe schon etwas anderes: ein Ton im Schrittfeld, in der Schrittaufnahme und auf der Klaviatur, eine Kurve in
 * der Fahrt. Er gehört dort nie dem Studio, auch nicht mit Umschalt (das ist dort der Akzent). */
const EIGENE_BUCHSTABEN = '.schrittfeld,[data-aufnahme="ja"],.seq-klaviatur-huelle,.fahrt-flaeche';
/** Tasten, die den Fokus wandern lassen. */
const WANDERT = new Set(['Tab', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown']);

const artVon = (el) => String(el.type || 'text').toLowerCase();
const zusatz = (e) => !!(e.ctrlKey || e.altKey || e.metaKey);

/** Tippt an dieser Stelle jemand Text oder eine Zahl? Dann gehört jede Taste dem Feld. */
export function tipptHier(ziel) {
  const feld = ziel?.closest?.('input,textarea,[contenteditable]') ?? null;
  if (!feld) return false;
  if (feld.tagName === 'INPUT') return !KEIN_TEXT.has(artVon(feld));
  return feld.tagName === 'TEXTAREA' || feld.getAttribute('contenteditable') !== 'false';
}

/** Liegt ein Dialog über dem Studio (die Bühne, die Gestenkarte)? Dann gehören ihm Tasten und Rad, denn darunter sähe niemand, was sie
 * treffen. Er hält sie selbst auf; nur wer am Fenster in der Fangphase hört, kommt ihm zuvor und fragt hier. */
export const imDialog = (ziel) => !!ziel?.closest?.('dialog');

/** `rueckgaengig` oder `wiederholen`, wenn Strg+Z oder Strg+Y nicht dem Text gelten, in dem jemand tippt; sonst `null`. */
export function verlaufWunsch(e) {
  const k = String(e.key).toLowerCase();
  if (!(e.ctrlKey || e.metaKey) || !(k === 'z' || k === 'y') || tipptHier(e.target)) return null;
  return k === 'y' || e.shiftKey ? 'wiederholen' : 'rueckgaengig';
}

/** Drückt, schaltet oder öffnet sich dieses Element von sich aus mit der Leertaste? Ein Schieber tut es nicht. */
export function druecktSichSelbst(ziel) {
  const el = ziel?.closest?.('button,summary,select,input,[role="button"]') ?? null;
  return !!el && (el.tagName !== 'INPUT' || (KEIN_TEXT.has(artVon(el)) && artVon(el) !== 'range'));
}

/**
 * Umschalt + 1 bis 8: die Kachel der Besetzung, sonst `null`. Gelesen wird die Taste, nicht ihr Zeichen: Mit Umschalt wird aus
 * der 1 ein Ausrufezeichen. Eine Fläche mit eigenen Ziffern behält sie auch so.
 */
export function aufgabenTaste(e) {
  const umschalt = e.shiftKey === true;
  if (!umschalt || zusatz(e) || tipptHier(e.target) || e.target?.closest?.('[data-eigene-ziffern],dialog')) return null;
  const nr = /^Digit([1-8])$/.exec(String(e.code ?? ''))?.[1];
  return nr ? Number(nr) : null;
}

/**
 * Merkt sich für eine Karte, ob der Fokus mit der Tastatur gewandert ist, und beantwortet damit die Frage je Taste.
 *
 * @param {HTMLElement} wurzel die Karte des Studios
 */
export function erstelleTastenrecht(wurzel) {
  // Am Fenster, weil Tab oft von außerhalb der Karte hereinkommt, und in der Erfassungsphase, damit niemand vorgeht.
  const quelle = wurzel.ownerDocument?.defaultView ?? wurzel;
  let mitTastatur = false, wandert = false, leertasteGenommen = false;
  quelle.addEventListener('pointerdown', () => { mitTastatur = false; wandert = false; }, true);
  quelle.addEventListener('keydown', (e) => { wandert = WANDERT.has(e.key) && !zusatz(e); }, true);
  // Erst ein Fokus, der wirklich gewandert ist, zählt: Pfeile bewegen auch Noten, und ein Skript legt den Fokus zurück.
  quelle.addEventListener('focusin', () => { if (wandert) mitTastatur = true; }, true);
  // Ein Knopf löst beim Loslassen der Leertaste aus.
  quelle.addEventListener('keyup', (e) => {
    // Gewandert wird beim Drücken. Escape aus dem ganzen Schirm sieht die Seite nicht: Gälte der letzte Pfeil weiter, hielte die Leertaste
    // danach nicht die Musik an, sondern drückte den Knopf, dem ein Skript den Fokus zurückgab.
    wandert = false;
    if (e.key !== ' ' || !leertasteGenommen) return;
    leertasteGenommen = false; e.preventDefault();
  }, true);
  // Zuletzt, nach den Hörern des Felds: `blur` übernimmt den Wert (`change`), genau wie das Verlassen des Felds.
  wurzel.addEventListener('keydown', (e) => {
    const feld = e.target;
    if (e.key === 'Enter' && !e.defaultPrevented && feld?.tagName === 'INPUT' && artVon(feld) === 'number') feld.blur?.();
  });

  return {
    /** Tippt hier jemand? */
    tippt: (e) => tipptHier(e.target),
    /** Gehört diese Leertaste dem Studio? */
    leertaste: (e) => e.key === ' ' && !zusatz(e) && !tipptHier(e.target) && !(mitTastatur && druecktSichSelbst(e.target)),
    /** Die Ziffer 1 bis 8, die dem Studio gehört, sonst `null`. */
    ziffer(e) {
      if (!/^[1-8]$/.test(e.key) || zusatz(e) || tipptHier(e.target)) return null;
      if (e.target?.closest?.('[data-eigene-ziffern]')) return null;
      return mitTastatur && e.target?.closest?.('select') ? null : Number(e.key);
    },
    /**
     * Der Buchstabe (klein), der dem Studio gehört, sonst `null`. Steht die Bildschirmklaviatur offen, tippt man Töne: Dann gilt
     * er nur mit Umschalt.
     */
    buchstabe(e) {
      const k = String(e.key).toLowerCase();
      if (!/^[a-z]$/.test(k) || zusatz(e) || tipptHier(e.target) || e.target?.closest?.(EIGENE_BUCHSTABEN)) return null;
      if (mitTastatur && e.target?.closest?.('select')) return null;
      return e.shiftKey || !wurzel.querySelector?.('.seq-klaviatur-huelle')?.open ? k : null;
    },
    verlauf: verlaufWunsch,
    /** Steht der Fokus nach einem Mausgriff noch am Drehknopf? Dort geht vor, was im Studio gerade etwas bedeutet. */
    knopfNachMaus: (e) => !mitTastatur && !zusatz(e) && e.target?.tagName === 'INPUT' && artVon(e.target) === 'range',
    /** Das Studio nimmt die Taste: Niemand sonst bekommt sie, auch nicht beim Loslassen. */
    nimm(e) { leertasteGenommen = e.key === ' '; e.preventDefault(); e.stopImmediatePropagation(); },
  };
}
