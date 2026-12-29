/**
 * Rückgängig gehört der Sitzung; nach einem Neustart ist dies der Weg zurück. Ein Stand öffnet sich als eigenes Projekt,
 * das offene bleibt, wie es ist.
 *
 * Eine Zeile im Projektband: das Zeichen und je Stand sein Zeitpunkt als Taste.
 */
import { symbol } from './symbole.js';

const TAG_MS = 86_400_000, NAME_MAX = 64;
const zwei = n => String(n).padStart(2, '0');

export function standZeit(zeitMs, jetzt = Date.now()) {
  const d = new Date(zeitMs), heute = new Date(jetzt);
  const mittag = x => new Date(x.getFullYear(), x.getMonth(), x.getDate(), 12).getTime();
  // Von Mittag zu Mittag gerechnet: Der Tag der Zeitumstellung hat 23 oder 25 Stunden.
  const tage = Math.round((mittag(heute) - mittag(d)) / TAG_MS), uhr = `${zwei(d.getHours())}:${zwei(d.getMinutes())}`;
  if (tage === 0) return `heute ${uhr}`;
  if (tage === 1) return `gestern ${uhr}`;
  return `${zwei(d.getDate())}.${zwei(d.getMonth() + 1)}.${tage < 330 ? '' : zwei(d.getFullYear() % 100)} ${uhr}`;
}

/** Der Name des geöffneten Stands. Der zweite aus derselben Quelle heißt „… 23-41 2“. */
export function standName(name, zeitMs, belegt = new Set()) {
  const d = new Date(zeitMs), stamm = name.replace(/ Stand \d{4}-\d\d-\d\d \d\d-\d\d( \d+)?$/, '');
  for (let nr = 1; ; nr++) {
    const zusatz = ` Stand ${d.getFullYear()}-${zwei(d.getMonth() + 1)}-${zwei(d.getDate())} ${zwei(d.getHours())}-${zwei(d.getMinutes())}${nr > 1 ? ` ${nr}` : ''}`;
    const voll = stamm.slice(0, NAME_MAX - zusatz.length).trimEnd() + zusatz;
    if (!belegt.has(voll)) return voll;
  }
}

/** `projekt()`: der Name des offenen Projekts; `oeffnen(name, zeitMs)`: ein Griff nach einem Stand. */
export function ruesteSeqStaende({host, token, projekt, oeffnen, hole = (...a) => fetch(...a)}) {
  const zeile = document.createElement('div'); zeile.className = 'seq-staende'; zeile.hidden = true;
  zeile.setAttribute('role', 'group'); zeile.setAttribute('aria-label', 'Frühere Stände dieses Projekts');
  const kopf = document.createElement('span'); kopf.className = 'seq-staende-kopf';
  if (typeof document.createElementNS === 'function') kopf.append(symbol('uhr', 14));
  kopf.append('Früher');
  const tasten = document.createElement('div'); tasten.className = 'seq-staende-tasten';
  zeile.append(kopf, tasten); host.append(zeile);
  let anfrage = 0, gesperrt = false;
  const frage = (weg, werte) => hole(`${weg}?${new URLSearchParams({...werte, token: token()})}`);
  function zeichne(name, staende) {
    zeile.hidden = !staende.length;
    tasten.replaceChildren(...staende.map(({zeit_ms: zeit}) => {
      const taste = document.createElement('button'); taste.type = 'button';
      taste.className = 'knopf knopf-still knopf-schmal'; taste.textContent = standZeit(zeit); taste.disabled = gesperrt;
      taste.title = 'Diesen Stand als eigenes Projekt öffnen. Das offene bleibt, wie es ist.';
      taste.addEventListener('click', () => oeffnen(name, zeit));
      return taste;
    }));
  }
  async function lesen() {
    const name = projekt(), nr = ++anfrage;
    let staende = [];
    try {
      const r = name ? await frage('/projekt-staende', {name}) : null;
      if (r?.ok) staende = (await r.json()).staende ?? [];
    } catch { /* Ohne Verbindung gibt es hier nichts zu wählen; dass sie fehlt, sagt der Kopf der Seite. */ }
    if (nr === anfrage) zeichne(name, staende);
  }
  // Gelesen wird, wenn die Projektklappe aufgeht: Dann bekommt das Band eine Breite.
  if (typeof ResizeObserver === 'function') {
    let offen = false;
    new ResizeObserver(([e]) => {
      const jetzt = e.contentRect.width > 0;
      if (jetzt && !offen) void lesen();
      offen = jetzt;
    }).observe(host);
  }
  return {
    lesen,
    sperren(an) { if (an !== gesperrt) { gesperrt = an; for (const k of tasten.children) k.disabled = an; } },
    /** Das kanonische Dokument eines Stands. */
    async dokument(name, zeit) {
      const r = await frage('/projekt-stand', {name, zeit: String(zeit)});
      if (!r.ok) throw Error(r.status === 404 ? 'Diesen Stand gibt es nicht mehr.' : `Stand nicht lesbar: ${await r.text()}`);
      return r.json();
    },
  };
}
