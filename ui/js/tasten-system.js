// Mac-Tasten an einer Stelle. Lädt auf jeder Seite vor allen anderen Modulen; unter Windows und Linux tut die Datei nichts.

/** Ob diese Seite auf einem Mac läuft. */
export const istMac = (nav) => /mac/i.test(nav?.userAgentData?.platform || nav?.platform || '');

const OHNE_TEXT = /^(?:button|checkbox|color|file|image|radio|range|reset|submit)$/;
/** Ein Feld, in dem die Rücktaste ein Zeichen löscht. */
const imText = (el) => el?.isContentEditable === true || el?.tagName === 'TEXTAREA' || (el?.tagName === 'INPUT' && !OHNE_TEXT.test(el.type));
const ZUSATZTASTEN = new Set(['Meta', 'Control', 'Alt', 'Shift', 'CapsLock', 'Fn']);

/** Überdeckt die Leser in einem Fenster. Nur auf dem Mac rufen, und einmal. */
export function stelleTastenUm(fenster) {
  const { KeyboardEvent, MouseEvent, WheelEvent } = fenster;
  const leser = (klasse, name) => Object.getOwnPropertyDescriptor(klasse.prototype, name).get;
  const ueberdecke = (klasse, name, get) => Object.defineProperty(klasse.prototype, name, { get, configurable: true, enumerable: true });
  const tStrg = leser(KeyboardEvent, 'ctrlKey'), tCmd = leser(KeyboardEvent, 'metaKey'), tKey = leser(KeyboardEvent, 'key');
  const mStrg = leser(MouseEvent, 'ctrlKey'), mCmd = leser(MouseEvent, 'metaKey'), mKnopf = leser(MouseEvent, 'button');

  ueberdecke(KeyboardEvent, 'ctrlKey', function strg() { return tStrg.call(this) || tCmd.call(this); });
  ueberdecke(KeyboardEvent, 'metaKey', function cmd() { tCmd.call(this); return false; });
  ueberdecke(MouseEvent, 'ctrlKey', function strg() { return mCmd.call(this); });
  ueberdecke(MouseEvent, 'metaKey', function cmd() { mCmd.call(this); return false; });
  ueberdecke(WheelEvent, 'ctrlKey', function strg() { return mStrg.call(this) || mCmd.call(this); });
  ueberdecke(MouseEvent, 'button', function knopf() {
    const k = mKnopf.call(this);
    return k === 0 && mStrg.call(this) && (this.type === 'pointerdown' || this.type === 'mousedown') ? 2 : k;
  });
  ueberdecke(KeyboardEvent, 'key', function key() {
    const k = tKey.call(this);
    // Die Löschtaste des MacBooks schickt Backspace; Entf gibt es dort nur mit fn.
    if (k === 'Backspace') return this.target && !imText(this.target) ? 'Delete' : k;
    // Alt macht aus dem Buchstaben ein Sonderzeichen; gemeint ist die Taste. Was ein gewöhnliches Zeichen ergibt ([ oder @), bleibt.
    if (this.altKey && (k === 'Dead' || (k.length === 1 && k > '~'))) {
      const taste = /^(?:Key([A-Z])|Digit(\d))$/.exec(this.code);
      if (taste) return taste[2] ?? (this.shiftKey ? taste[1] : taste[1].toLowerCase());
    }
    return k;
  });

  // Käme nach dem Rechtsklick noch ein Klick, löste er aus, was unter dem Menü liegt. `detail` 0 ist ein Klick mit der Tastatur.
  fenster.addEventListener('click', (e) => { if (mStrg.call(e) && e.detail > 0) { e.preventDefault(); e.stopImmediatePropagation(); } }, true);

  // Solange Cmd gedrückt ist, meldet der Mac das Loslassen anderer Tasten nicht. Wer Gehaltenes zählt, wartete für immer: Es wird mit
  // dem Loslassen von Cmd nachgereicht.
  const gehalten = new Map();
  fenster.addEventListener('keydown', (e) => { if (!ZUSATZTASTEN.has(e.key)) gehalten.set(e.code, e.key); }, true);
  fenster.addEventListener('keyup', (e) => {
    if (e.key !== 'Meta') { gehalten.delete(e.code); return; }
    const rest = [...gehalten];
    gehalten.clear();
    for (const [code, key] of rest) e.target.dispatchEvent(new KeyboardEvent('keyup', { code, key, bubbles: true, cancelable: true }));
  }, true);
  fenster.addEventListener('blur', () => gehalten.clear());
}

/** Tastennamen, wie sie auf dem Mac heißen. „Alt“ nur, wo die Taste gemeint ist: So heißt auch eine Chorstimme. */
export function macTasten(text) {
  return String(text)
    // Eine Lesehilfe für die kurzen Schilder; auf dem Mac stehen dort seine eigenen Zeichen.
    .replace(': ^ ist Strg, ⇧ ist Umschalt', '')
    .replace(/(?<!\p{L})Strg(?!\p{L})/gu, '⌘').replace(/^\^(?=[A-Z]$)/, '⌘')
    .replace(/(?<!\p{L})Entf(?!\p{L})/gu, '⌫').replace(/(?<!\p{L})Umschalt(?!\p{L})/gu, '⇧')
    .replace(/(?<!\p{L})Alt(?= ?\+|-(?:Klick|Rad)|: frei| (?:beim|dabei|frei|gedrückt|gehalten|hebt|lässt|macht|schaltet)(?!\p{L}))/gu, '⌥')
    .replace(/(?<=\+ ?|(?<!\p{L})mit )Alt(?!\p{L})/gu, '⌥');
}

const MAC = typeof document !== 'undefined' && typeof navigator !== 'undefined' && istMac(navigator);

/** Ein Text mit Tastennamen, wie dieser Rechner sie nennt. Für die Stellen, durch die viele Texte laufen: Hinweise, Hilfetafeln, Menüs. */
export const tasten = (text) => (MAC ? macTasten(text) : text);

/** Dasselbe für alle Tastenkappen (`<kbd>`), die in `wurzel` schon stehen. */
export function schreibeKappen(wurzel = document) {
  if (MAC) for (const kappe of wurzel.querySelectorAll('kbd')) kappe.textContent = macTasten(kappe.textContent);
}

if (MAC && typeof KeyboardEvent === 'function') { stelleTastenUm(window); schreibeKappen(); }
