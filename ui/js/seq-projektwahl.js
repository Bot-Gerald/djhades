/**
 * Die Projekte des Studios zum Suchen und Öffnen, dazu die Regeln für einen Projektnamen.
 *
 * Hier steht das zuletzt gesicherte zuerst, jedes Wort im Feld engt ein, und ein Griff öffnet.
 */
import { symbol } from './symbole.js';
import { seqProjektAnzeige } from './seq-projekt.js';
import { standZeit } from './seq-staende.js';

/** So viele Zeilen baut die Liste auf einmal; weitere kommen beim Rollen dazu. */
const STUECK = 60, NAME_MAX = 64;
const UMLAUT = {ä: 'ae', ö: 'oe', ü: 'ue', Ä: 'Ae', Ö: 'Oe', Ü: 'Ue', ß: 'ss'};

/** Ein Projektname ist auch ein Dateiname: Buchstaben, Ziffern, Leerzeichen, - und _ (`name_erlaubt` in `projekte.rs`).
 * Umlaute werden ausgeschrieben, alles andere fällt weg, und zwar beim Tippen: Man sieht, wie das Stück heißen wird. */
export const projektName = text => String(text ?? '').replace(/[äöüÄÖÜß]/g, c => UMLAUT[c]).normalize('NFD')
  .replace(/[^A-Za-z0-9 _-]/g, '').replace(/ {2,}/g, ' ').trimStart().slice(0, NAME_MAX);

/** Der Name, wenn er frei ist, sonst mit der nächsten Zahl. Groß und klein zählt nicht: Es ist auch ein Dateiname. */
export function freierProjektName(name, belegt = []) {
  const da = new Set([...belegt].map(n => n.toLowerCase()));
  for (let nr = 1; ; nr++) {
    const zusatz = nr > 1 ? ` ${nr}` : '', voll = name.slice(0, NAME_MAX - zusatz.length).trimEnd() + zusatz;
    if (!da.has(voll.toLowerCase())) return voll;
  }
}

/** Ein Stück, das nur nach seiner Uhrzeit heißt, verliert dabei Sekunden und Kennung. */
export function kopieName(name, belegt = []) {
  const stamm = name.replace(/^(Sequenzer|Version) (\d{4}-\d\d-\d\d \d\d-\d\d)-\d\d-\w+$/, (_g, art, zeit) => `${art === 'Sequenzer' ? 'Beat' : art} ${zeit}`)
    .replace(/ Kopie( \d+| [0-9a-f]{8})?$/, '');
  return freierProjektName(`${stamm.slice(0, NAME_MAX - 9).trimEnd()} Kopie`, belegt);
}

/** Buchstabe für Buchstabe klein und ohne Akzent, in derselben Länge wie der Text. */
const falte = text => [...text].map(c => (c.normalize('NFD')[0] ?? c).toLowerCase()[0] ?? c).join('');

/** Wo die Wörter der Suche im Namen stehen. `null`: Eines fehlt. */
export function fundstellen(name, suche) {
  const text = falte(name), stellen = [];
  for (const wort of falte(suche).split(/\s+/).filter(Boolean)) {
    const von = text.indexOf(wort);
    if (von < 0) return null;
    stellen.push([von, von + wort.length]);
  }
  stellen.sort((a, b) => a[0] - b[0]);
  return stellen.reduce((aus, [von, bis]) => {
    const letzte = aus.at(-1);
    if (letzte && von <= letzte[1]) letzte[1] = Math.max(letzte[1], bis); else aus.push([von, bis]);
    return aus;
  }, []);
}

/** `oeffnen(name)`: ein Griff nach einem anderen Stück; `lesen()`: holt die Liste frisch, danach ruft der Wirt `setze`. `start`: die
 * Gruppe der Startprojekte (`startprojekte.js`) zwischen Suche und eigener Liste; dasselbe Feld sucht in beiden. */
export function erstelleProjektwahl({oeffnen, lesen, start = null, jetzt = () => Date.now()}) {
  const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className: klasse, textContent: text});
  const bild = typeof document.createElementNS === 'function' ? symbol : null;
  const element = baue('div', 'seq-projektwahl');
  const zeile = baue('label', 'seq-pw-suche'), feld = baue('input', 'seq-pw-feld'), zahl = baue('span', 'seq-pw-zahl');
  feld.type = 'search'; feld.autocomplete = 'off'; feld.spellcheck = false; feld.placeholder = 'Projekt suchen';
  for (const [k, v] of [['role', 'combobox'], ['aria-label', 'Projekt suchen'], ['aria-autocomplete', 'list'], ['aria-expanded', 'true'], ['aria-controls', 'seq-pw-liste']]) feld.setAttribute(k, v);
  zahl.setAttribute('role', 'status');
  if (bild) zeile.append(bild('suche', 16));
  zeile.append(feld, zahl);
  const liste = baue('div', 'seq-pw-liste'); liste.id = 'seq-pw-liste';
  liste.setAttribute('role', 'listbox'); liste.setAttribute('aria-label', 'Projekte, das zuletzt gesicherte zuerst');
  element.append(zeile, ...(start ? [start.element] : []), liste);

  let projekte = [], signatur = '', offen = null, treffer = [], gebaut = 0, aktiv = -1, gesperrt = false;
  const zeilen = () => liste.children;
  function baueZeile({p, name, stellen}, nr) {
    const z = baue('div', 'seq-pw-zeile'), wort = baue('span', 'seq-pw-name'); z.id = `seq-pw-${nr}`; z.hadesName = wort.hadesName = name === p.name; // eigene Namen bleiben (js/sprache.js)
    z.dataset.name = p.name; z.setAttribute('role', 'option'); z.setAttribute('aria-selected', String(nr === aktiv)); z.title = name;
    let ab = 0;
    for (const [von, bis] of stellen) { wort.append(name.slice(ab, von), Object.assign(document.createElement('b'), {hadesName: true, textContent: name.slice(von, bis)})); ab = bis; }
    wort.append(name.slice(ab));
    if (p.name === offen) { z.setAttribute('aria-current', 'true'); if (bild) z.append(bild('haken', 14)); }
    z.append(wort, baue('span', 'seq-pw-zeit', p.zeit_ms ? standZeit(p.zeit_ms, jetzt()) : ''));
    return z;
  }
  function mehr() {
    if (gebaut >= treffer.length) return false;
    const neu = treffer.slice(gebaut, gebaut + STUECK).map((t, i) => baueZeile(t, gebaut + i));
    gebaut += neu.length; liste.append(...neu);
    return true;
  }
  function waehle(nr, zeigen = true) {
    zeilen()[aktiv]?.setAttribute('aria-selected', 'false');
    aktiv = Math.max(-1, Math.min(nr, treffer.length - 1));
    while (aktiv >= gebaut && mehr());
    const z = zeilen()[aktiv];
    if (!z) { feld.removeAttribute('aria-activedescendant'); return; }
    z.setAttribute('aria-selected', 'true'); feld.setAttribute('aria-activedescendant', z.id);
    if (zeigen) z.scrollIntoView?.({block: 'nearest'});
  }
  function zeichne() {
    const suche = feld.value.trim();
    start?.suche(suche);
    treffer = [];
    for (const p of projekte) {
      const name = seqProjektAnzeige(p.name), stellen = fundstellen(name, suche);
      if (stellen || fundstellen(p.name, suche)) treffer.push({p, name, stellen: stellen ?? []});
    }
    gebaut = 0; aktiv = -1; liste.replaceChildren(); mehr();
    if (!treffer.length) liste.append(baue('div', 'seq-pw-leer', projekte.length ? 'Kein Projekt mit diesem Namen' : 'Noch kein Projekt'));
    zahl.textContent = suche ? `${treffer.length} von ${projekte.length}` : String(projekte.length);
    liste.scrollTop = 0;
    waehle(suche && treffer.length ? 0 : -1, false);
  }
  function nimm(name) {
    if (gesperrt || !name) return;
    if (name === offen) element.dispatchEvent(new CustomEvent('seqprojektfertig', {bubbles: true}));
    else oeffnen(name);
  }
  feld.addEventListener('focus', () => { feld.select?.(); void lesen(); });
  feld.addEventListener('input', zeichne);
  feld.addEventListener('keydown', e => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); waehle(aktiv + (e.key === 'ArrowDown' ? 1 : aktiv > 0 ? -1 : 0)); }
    else if (e.key === 'Enter') { e.preventDefault(); nimm(treffer[aktiv]?.p.name); }
    // Das erste Escape leert die Suche, das zweite schließt die Klappe.
    else if (e.key === 'Escape' && feld.value) { e.preventDefault(); e.stopPropagation(); feld.value = ''; zeichne(); }
  });
  // Der Fokus bleibt im Feld: Wer weitertippt, sucht weiter.
  liste.addEventListener('pointerdown', e => { if (e.target.closest?.('.seq-pw-zeile')) e.preventDefault(); });
  liste.addEventListener('click', e => nimm(e.target.closest?.('.seq-pw-zeile')?.dataset.name));
  liste.addEventListener('scroll', () => { if (liste.scrollTop + liste.clientHeight > liste.scrollHeight - 120) mehr(); }, {passive: true});
  return {
    element,
    /** Die Liste der Engine: `{name, zeit_ms}`, das zuletzt gesicherte zuerst. */
    setze(neue) {
      const s = neue.map(p => `${p.name}|${p.zeit_ms}`).join('\n');
      if (s === signatur) return;
      signatur = s; projekte = neue; start?.eigene(neue.length); zeichne();
    },
    /** Welches Stück gerade offen ist. */
    offen(name) { if (name !== offen) { offen = name; feld.value = ''; zeichne(); } },
    sperren(an) { if (an !== gesperrt) { gesperrt = an; element.dataset.gesperrt = String(an); liste.setAttribute('aria-disabled', String(an)); start?.sperren(an); } },
  };
}
