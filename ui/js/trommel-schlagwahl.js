// Die Wahl unter den echten Schlägen: `‹ Conga offen ›` über den Reglern der Stimme. Die Pfeile gehen einen weiter, der
// Name öffnet alle auf einen Blick: nach Familien, jeder mit dem Wellenbild seiner Aufnahme.
import { SCHLAGWERK, schlagWelle } from './schlagwerk-bilder.js';
import { symbol } from './symbole.js';

const FAMILIEN = Object.freeze({ conga: 'Congas', bongo: 'Bongos', darbuka: 'Darbuka', rahmentrommel: 'Rahmentrommeln', cajon: 'Kistentrommel',
  hand: 'Hände', holz: 'Holz', shaker: 'Shaker', schellen: 'Schellen', glocke: 'Glocken', metall: 'Metall', gong: 'Gongs' });
/** Was schon als Überschrift dasteht, wiederholt der Eintrag nicht: unter „Bongos“ heißt es „Tief gedämpft“. */
const VORSILBE = Object.freeze({ bongo: 'Bongo ', darbuka: 'Darbuka ', rahmentrommel: 'Rahmentrommel ', cajon: 'Kistentrommel ', shaker: 'Shaker ', gong: 'Gong ' });
const kurzname = (name, familie) => {
  const v = VORSILBE[familie];
  const rest = v && name.startsWith(v) ? name.slice(v.length) : name;
  return rest.charAt(0).toUpperCase() + rest.slice(1);
};
const NS = 'http://www.w3.org/2000/svg';
/** Alle Bilder stehen auf derselben Zeitachse, damit man kurz und lang vergleicht; was länger klingt, läuft hinaus. */
const BILD_S = 0.9, BILD_B = 44, BILD_H = 15;
function wellenBild(nr) {
  const w = schlagWelle(nr), n = w.werte.length / 2;
  let d = '';
  for (let x = 0; x < BILD_B; x += 1) {
    const c = Math.floor(x / BILD_B * BILD_S / w.dauer * n);
    if (c >= n) break;
    const oben = BILD_H / 2 * (1 - w.werte[2 * c + 1]), unten = BILD_H / 2 * (1 - w.werte[2 * c]);
    d += `M${x} ${oben.toFixed(1)}h1V${Math.max(unten, oben + 0.8).toFixed(1)}h-1z`;
  }
  const svg = document.createElementNS(NS, 'svg');
  for (const [k, v] of Object.entries({ viewBox: `0 0 ${BILD_B} ${BILD_H}`, width: String(BILD_B), height: String(BILD_H), 'aria-hidden': 'true' })) svg.setAttribute(k, v);
  const p = document.createElementNS(NS, 'path');
  p.setAttribute('d', d);
  svg.append(p);
  return svg;
}

/**
 * @param {HTMLElement} eltern
 * @param {{ namen: string[], beiWahl: (nr: number) => void, signal: AbortSignal }} o  `namen[0]` heißt: nach der Note
 */
export function erstelleSchlagwahl(eltern, { namen, beiWahl, signal }) {
  const s = { signal };
  let jetzt = 0;
  const taste = (platz, klasse, satz) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = klasse;
    if (satz) { b.title = satz; b.setAttribute('aria-label', satz); }
    platz.append(b);
    return b;
  };
  const box = document.createElement('div');
  box.className = 'tf-schlagwahl';
  box.setAttribute('role', 'group');
  box.setAttribute('aria-label', 'Schlag');
  const zurueck = taste(box, 'tf-schlagpfeil', 'Vorheriger Schlag');
  zurueck.append(symbol('links', 12));
  const name = taste(box, 'tf-schlagname');
  name.setAttribute('aria-haspopup', 'listbox');
  name.setAttribute('aria-expanded', 'false');
  const vor = taste(box, 'tf-schlagpfeil', 'Nächster Schlag');
  vor.append(symbol('rechts', 12));
  const liste = document.createElement('div');
  liste.className = 'tf-schlagliste';
  liste.setAttribute('role', 'listbox');
  liste.setAttribute('aria-label', 'Alle Schläge');
  liste.popover = 'manual';
  /** Knöpfe in der Reihenfolge der Tafel; gebaut beim ersten Öffnen. */
  let eintraege = [];
  const jeNr = new Map();
  function baue() {
    if (eintraege.length) return;
    for (const [familie, titel] of Object.entries(FAMILIEN)) {
      const gruppe = document.createElement('div');
      gruppe.className = 'tf-schlagfamilie';
      gruppe.setAttribute('role', 'group');
      gruppe.setAttribute('aria-label', titel);
      const kopf = document.createElement('span');
      kopf.textContent = titel;
      gruppe.append(kopf);
      SCHLAGWERK.forEach(([, f], i) => {
        if (f !== familie) return;
        const b = taste(gruppe, 'tf-schlageintrag');
        b.setAttribute('role', 'option');
        b.setAttribute('aria-selected', String(i + 1 === jetzt));
        b.append(wellenBild(i + 1), kurzname(namen[i + 1] ?? '', f));
        b.setAttribute('aria-label', namen[i + 1] ?? '');
        b.addEventListener('click', () => beiWahl(i + 1), s);
        jeNr.set(i + 1, b);
        eintraege.push(b);
      });
      liste.append(gruppe);
    }
  }
  box.append(liste);
  eltern.append(box);
  const offen = () => name.getAttribute('aria-expanded') === 'true';
  function zu() {
    if (!offen()) return;
    name.setAttribute('aria-expanded', 'false');
    try { liste.hidePopover(); } catch { /* schon zu */ }
  }
  function auf() {
    baue();
    name.setAttribute('aria-expanded', 'true');
    liste.showPopover();
    const r = name.getBoundingClientRect();
    const l = liste.getBoundingClientRect();
    liste.style.left = `${Math.round(Math.max(8, Math.min(innerWidth - l.width - 8, r.left)))}px`;
    liste.style.top = `${Math.round(Math.max(8, r.top - l.height - 6 >= 8 ? r.top - l.height - 6 : Math.min(innerHeight - l.height - 8, r.bottom + 6)))}px`;
    (jeNr.get(jetzt) ?? eintraege[0]).focus({ preventScroll: true });
  }
  const schritt = (n) => beiWahl(((jetzt - 1 + n + namen.length - 1) % (namen.length - 1)) + 1);
  zurueck.addEventListener('click', () => schritt(-1), s);
  vor.addEventListener('click', () => schritt(1), s);
  name.addEventListener('click', () => (offen() ? zu() : auf()), s);
  globalThis.addEventListener?.('pointerdown', (e) => { if (offen() && !box.contains(e.target)) zu(); }, { signal, capture: true });
  liste.addEventListener('keydown', (e) => {
    const i = eintraege.indexOf(document.activeElement);
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); zu(); name.focus({ preventScroll: true }); return; }
    const n = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: eintraege.length - 1 }[e.key];
    if (n === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    eintraege[(n + eintraege.length) % eintraege.length].focus();
  }, s);
  return {
    element: box,
    zeige(nr) {
      if (nr === jetzt && name.textContent) return;
      jeNr.get(jetzt)?.setAttribute('aria-selected', 'false');
      jetzt = nr;
      name.textContent = nr ? namen[nr] ?? '' : 'Nach der Note';
      jeNr.get(nr)?.setAttribute('aria-selected', 'true');
    },
    zu,
    weg() { zu(); box.remove(); },
  };
}
