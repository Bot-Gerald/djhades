// Laedt ui/js/sprache.js ohne Browser.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const STAMM = join(fileURLToPath(new URL('.', import.meta.url)), '..', '..');

export function lade({ sprache = 'en', wahl = sprache, rechner = 'de-DE', buch = null, liste = true } = {}) {
  const lies = (o, n, v = '') => Object.defineProperty(o, n, { configurable: true, enumerable: true, get() { return this[`_${n}`] ?? v; }, set(x) { this[`_${n}`] = String(x); } });
  class Node { constructor() { this.nodeType = 1; } }
  class CharacterData extends Node { constructor(t = '') { super(); this.nodeType = 3; this._data = t; } }
  class Element extends Node {
    constructor(name = 'DIV') { super(); this.tagName = name; this.merkmale = new Map(); this.isConnected = true; }
    get firstChild() { return this.kinder?.[0] ?? null; }
    setAttribute(n, v) { this.merkmale.set(n, String(v)); } getAttribute(n) { return this.merkmale.get(n) ?? null; } hasAttribute(n) { return this.merkmale.has(n); } removeAttribute(n) { this.merkmale.delete(n); } append() {}
  }
  lies(CharacterData.prototype, 'data');
  Object.defineProperty(Node.prototype, 'nodeValue', { configurable: true, get() { return this.data; }, set(v) { this.data = v; } });
  Object.defineProperty(Node.prototype, 'textContent', { configurable: true, get() { return this.nodeType === 3 ? this._data : (this.kinder ?? []).map((k) => k._data).join(''); }, set(v) { if (this.nodeType === 3) this._data = String(v); else this.kinder = v === '' || v == null ? [] : [new CharacterData(String(v))]; } });
  lies(Element.prototype, 'innerHTML');
  const art = (eltern, ...felder) => { const K = class extends eltern {}; for (const f of felder) lies(K.prototype, f); return K; };
  for (const f of ['ariaLabel', 'ariaDescription', 'ariaValueText']) lies(Element.prototype, f);
  const HTMLElement = art(Element, 'title');
  class Document extends Node { createTextNode(t) { return new CharacterData(String(t)); } createElement(n) { return new HTMLElement(n.toUpperCase()); } addEventListener() {} createTreeWalker() { return { nextNode: () => null }; } }
  lies(Document.prototype, 'title');
  const document = new Document(); document.documentElement = new HTMLElement('HTML'); document.head = new HTMLElement('HEAD');
  class CanvasRenderingContext2D { fillText(t) { this.zuletzt = t; } strokeText(t) { this.zuletzt = t; } measureText(t) { return { width: t.length }; } }
  const speicher = new Map(wahl ? [['hades-sprache', wahl]] : []);
  const fenster = {
    Node, CharacterData, Element, HTMLElement, Document, document, CanvasRenderingContext2D, DocumentFragment: class extends Node {}, HTMLInputElement: art(HTMLElement, 'placeholder', 'value'), HTMLTextAreaElement: art(HTMLElement, 'placeholder'),
    HTMLImageElement: art(HTMLElement, 'alt'), HTMLOptGroupElement: art(HTMLElement, 'label'), HTMLOptionElement: art(HTMLElement, 'label', 'text'), Option: class { constructor(t = '') { this.textContent = t; } },
    MutationObserver: class { observe() {} disconnect() {} takeRecords() { return []; } }, navigator: { language: rechner }, hadesSpracheFehlt: liste ? new Map() : null, // mit Liste geht jeder Text den langen Weg, damit keiner fehlt
    localStorage: { getItem: (k) => speicher.get(k) ?? null, setItem: (k, v) => speicher.set(k, v), removeItem: (k) => speicher.delete(k) },
    XMLHttpRequest: class { open(a, w) { this.weg = w; } send() { this.responseText = buch ? JSON.stringify(buch) : readFileSync(join(STAMM, 'ui', this.weg), 'utf8'); } },
  };
  fenster.window = fenster;
  vm.runInNewContext(readFileSync(join(STAMM, 'ui/js/sprache.js'), 'utf8'), fenster, { filename: 'sprache.js' });
  return { fenster, api: fenster.hadesSprache, text: fenster.hadesSprache.text, fehlt: fenster.hadesSpracheFehlt };
}
