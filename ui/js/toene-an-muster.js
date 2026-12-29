// Die Töne einer Spur an andere Muster geben: Eine Basslinie steht mit einem Schritt in jedem Muster.
//
// Kopiert wird, was die Spur in diesem Muster spielt, mit Anschlag, Länge, Wirbel, Chance und Runde.
import { symbol } from './symbole.js';

const tickVon = (z) => Number(z?.tick ?? 0);
const musterMit = (projekt, id) => projekt.patterns.find((m) => m.id === id) ?? null;

// ── Rechnung ─────────────────────────────────────────────────────────────────────────────────────────────

/** Noten aus einem Muster der Länge `lang` (Ticks) für eines der Länge `ende`: wiederholt, bis es voll ist, am Ende abgeschnitten.
 * `neueId()` gibt jeder ihre Kennung; alles andere an ihr bleibt. */
export function notenFuellen(noten, lang, ende, neueId) {
  const heraus = [];
  for (let ab = 0; lang > 0 && ab < ende; ab += lang) for (const n of noten) {
    const start = ab + tickVon(n.start);
    if (start >= ende) continue;
    heraus.push({ ...n, id: neueId(), start: { ...n.start, tick: start }, duration: start + tickVon(n.duration) > ende ? { tick: ende - start, subTick: 0 } : n.duration,
      originalStart: n.originalStart ? { ...n.originalStart, tick: tickVon(n.originalStart) + ab } : null });
  }
  return heraus;
}

/** Dieselben Noten, gleich in welcher Reihenfolge und unter welcher Kennung? */
const abdruck = (noten) => JSON.stringify(noten.map(({ id: _id, originalStart: _von, ...n }) => JSON.stringify(Object.entries(n).sort(([a], [b]) => (a < b ? -1 : 1)))).sort());

const vonSpuren = (muster, spuren) => (muster?.notes ?? []).filter((n) => spuren.includes(n.trackId));

/**
 * Was in den Mustern `ids` mit den Tönen von `spuren` geschähe: je Muster `{ id, nr, hier, gleich, eigen, leer }`. `hier`: Von dort kommen
 * sie. `gleich`: Sie stehen schon genau so da.
 */
export function toeneStand(projekt, { spuren, von, ids }) {
  const quelle = musterMit(projekt, von), noten = vonSpuren(quelle, spuren), lang = tickVon(quelle?.length);
  return ids.map((id, i) => {
    const m = musterMit(projekt, id), da = vonSpuren(m, spuren), hier = id === von;
    const gleich = hier || (!!m && abdruck(da) === abdruck(notenFuellen(noten, lang, tickVon(m.length), () => '')));
    return { id, nr: i + 1, hier, gleich, eigen: !gleich && da.length > 0, leer: !(m?.notes?.length > 0) };
  });
}

/** Eine neue Fassung, in der die Muster `nach` die Töne von `spuren` aus `von` spielen. Das übergebene Projekt bleibt. */
export function toeneAnMuster(projekt, { spuren, von, nach, neueId }) {
  const quelle = musterMit(projekt, von), noten = vonSpuren(quelle, spuren), ziele = new Set(nach.filter((id) => id !== von));
  if (!quelle || !ziele.size) return projekt;
  return { ...projekt, patterns: projekt.patterns.map((m) => (!ziele.has(m.id) ? m
    : { ...m, notes: [...m.notes.filter((n) => !spuren.includes(n.trackId)), ...notenFuellen(noten, tickVon(quelle.length), tickVon(m.length), neueId)] })) };
}

/** „Muster 2“, „Muster 2 und 5“, ab vieren „6 Mustern“: So bleibt der Satz eine Zeile. */
export const inMustern = (nummern) => (nummern.length > 3 ? `${nummern.length} Mustern` : `Muster ${nummern.length < 2 ? nummern.join('') : `${nummern.slice(0, -1).join(', ')} und ${nummern.at(-1)}`}`);

// ── Karte ────────────────────────────────────────────────────────────────────────────────────────────────

const el = (tag, klasse, text = '') => Object.assign(document.createElement(tag), { className: klasse, textContent: text });

/**
 * Öffnet die Karte unter `ausloeser`: je Muster eine Ziffer, an, wo die Töne hinkommen. Vorgewählt sind alle, in denen schon etwas steht.
 * @param {HTMLElement} ausloeser
 * @param {{ name: string, spuren: string[], projekt: () => object, von: string, schreibe: (lokal: (p: object) => object) => Promise<unknown>, melde: (satz: string) => void }} o
 *   `name` nennt die Spur; `schreibe` ist die Schlange des Schreibwegs für ein ganzes Dokument.
 */
export function toeneKarte(ausloeser, { name, spuren, projekt, von, schreibe, melde }) {
  const p = projekt(), ids = p?.globalSequencer?.state?.patternIds ?? [], stand = toeneStand(p, { spuren, von, ids }), zahl = vonSpuren(musterMit(p, von), spuren).length;
  const an = new Set(stand.filter((s) => !s.gleich && !s.leer).map((s) => s.id));
  const karte = el('div', 'seq-klangmenue tm-karte'), kopf = el('div', 'seq-klangmenue-kopf'), reihe = el('div', 'tm-reihe'), satz = el('p', 'tm-satz'), ja = el('button', 'seq-klangmenue-eintrag tm-ja'), ac = new AbortController(), s = { signal: ac.signal };
  karte.tabIndex = -1;
  karte.setAttribute('role', 'dialog');
  karte.setAttribute('aria-label', `Töne von ${name} an andere Muster`);
  kopf.append(symbol('noten', 16), el('span', '', name), symbol('rechts', 12));
  reihe.setAttribute('role', 'group'); reihe.setAttribute('aria-label', 'Muster');
  const knoepfe = stand.map((m) => {
    const k = el('button', 'seq-klangmenue-nr', String(m.nr));
    k.type = 'button';
    k.disabled = m.gleich;
    k.dataset.eigen = String(m.eigen); k.dataset.hier = String(m.hier); k.dataset.gleich = String(m.gleich && !m.hier);
    k.title = m.hier ? `Von hier: Muster ${m.nr}` : m.gleich ? `In Muster ${m.nr} stehen sie schon` : m.eigen ? `Muster ${m.nr}: ersetzt die Töne, die dort stehen` : m.leer ? `Muster ${m.nr} ist leer` : `Muster ${m.nr}`;
    k.setAttribute('aria-label', k.title);
    k.addEventListener('click', () => { if (an.has(m.id)) an.delete(m.id); else an.add(m.id); zeige(); });
    reihe.append(k);
    return [m, k];
  });
  satz.setAttribute('role', 'status');
  ja.type = 'button';
  ja.append(symbol('haken', 14), el('span', '', 'Übernehmen'));
  ja.addEventListener('click', () => void uebernehmen());
  karte.append(kopf, reihe, satz, ja);

  function zeige() {
    for (const [m, k] of knoepfe) if (!m.gleich) k.setAttribute('aria-pressed', String(an.has(m.id)));
    const ersetzt = stand.filter((m) => an.has(m.id) && m.eigen).map((m) => m.nr);
    satz.textContent = !zahl ? 'Hier spielt sie nichts: Dort wird sie still' : ersetzt.length ? `Ersetzt eigene Töne in ${inMustern(ersetzt)}` : stand.every((m) => m.gleich) ? 'Steht schon überall' : '';
    ja.disabled = !an.size;
  }
  function zu(fokus = true) {
    ac.abort(); karte.remove(); ausloeser.setAttribute?.('aria-expanded', 'false');
    if (fokus && ausloeser.isConnected) ausloeser.focus({ preventScroll: true });
  }
  async function uebernehmen() {
    if (!an.size) return;
    const nach = [...an], nummern = stand.filter((m) => an.has(m.id)).map((m) => m.nr), stamm = globalThis.crypto?.randomUUID?.() ?? `${Date.now().toString(36)}${Math.random().toString(36).slice(2)}`;
    zu();
    // Die Schlange rechnet die Änderung mehrmals, auf der Sicht und auf dem bestätigten Stand: Jedes Mal dieselben Kennungen.
    const lokal = (q) => { let n = 0; return toeneAnMuster(q, { spuren, von, nach, neueId: () => `seq-note:${stamm}:${n++}` }); };
    try { await schreibe(lokal); melde(`${name} steht jetzt auch in ${inMustern(nummern)} · Zurück nimmt es wieder`); } catch { /* Die Absage nennt der Schreibweg selbst. */ }
  }

  karte.addEventListener('keydown', (e) => {
    e.stopPropagation();
    const alle = [...karte.querySelectorAll('button:not(:disabled)')], i = alle.indexOf(document.activeElement), r = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (e.key === 'Escape') { e.preventDefault(); zu(); } else if (e.key === 'Tab') { zu(false); }
    else if (e.key === 'Enter') { e.preventDefault(); void uebernehmen(); } else if (r && alle.length) { e.preventDefault(); alle[(i + r + alle.length) % alle.length].focus(); }
  }, s);
  document.addEventListener('pointerdown', (e) => { if (!karte.contains(e.target)) zu(false); }, { capture: true, signal: ac.signal });
  zeige();
  document.body.append(karte);
  const k = ausloeser.getBoundingClientRect(), b = karte.getBoundingClientRect();
  karte.style.left = `${Math.round(Math.max(4, Math.min(k.left, innerWidth - b.width - 4)))}px`;
  karte.style.top = `${Math.round(k.bottom + 2 + b.height > innerHeight - 4 ? Math.max(4, k.top - 2 - b.height) : k.bottom + 2)}px`;
  (karte.querySelector('button:not(:disabled)') ?? karte).focus({ preventScroll: true });
  return { zu, karte };
}
