/**
 * Startprojekte: fertige Stücke, die neben der Oberfläche liegen (`startprojekte/verzeichnis.json`).
 *
 * Ein Griff legt eine eigene Kopie in den Projektordner und öffnet sie. Das Original bleibt beim Programm: Ein neues Paket bringt neue
 * Originale mit und fasst keine Kopie an.
 */
import { symbol } from './symbole.js';
import { fundstellen } from './seq-projektwahl.js';

const ORT = 'startprojekte/';
/** Ab so vielen eigenen Stücken steht die Gruppe zugeklappt da: Dann sucht man meist eines davon. */
const VIELE = 3;

/** Fehlt der Ordner, gibt es die Gruppe nicht. */
export async function liesVerzeichnis(hole = (...a) => fetch(...a)) {
  try {
    const r = await hole(`${ORT}verzeichnis.json`), v = r.ok ? await r.json() : null;
    return v?.schema === 'hades-startprojekte' && v.version === 1 && Array.isArray(v.projekte) ? v.projekte : [];
  } catch { return []; }
}

/**
 * Unter welchem Namen das Original aufgeht, und wie: `da` (eine unberührte Kopie liegt schon), `erneuern` (sie stammt aus einer früheren
 * Fassung) oder `neu` (der erste freie Name). `kopf(name)` nennt `{kennung, fassung, stand, unberuehrt, revision}` einer Datei oder `null`.
 */
export async function startZiel(stueck, belegt, kopf) {
  const da = new Map([...belegt].map(n => [n.toLowerCase(), n]));
  for (let nr = 1, alt = null; ; nr++) {
    const name = nr > 1 ? `${stueck.titel} ${nr}` : stueck.titel, hier = da.get(name.toLowerCase());
    if (!hier) return alt ?? {name, wie: 'neu'};
    const k = await kopf(hier);
    if (k?.kennung !== stueck.kennung || !k.unberuehrt) continue;
    if (k.fassung >= stueck.fassung) return {name: hier, wie: 'da'};
    alt ??= {name: hier, wie: 'erneuern', revision: k.revision, stand: k.stand};
  }
}

/** Der Weg zur Engine: liefert den Namen, unter dem das Original jetzt im Projektordner liegt. */
export function erstelleStartweg({token, namen, hole = (...a) => fetch(...a)}) {
  const adresse = werte => `/projekt?${new URLSearchParams({token: token(), format: 'kanonisch', ...werte})}`;
  async function kopf(name) {
    const r = await hole(adresse({name}));
    if (!r.ok) return null;
    const marke = (await r.json()).extensions?.startprojekt;
    return marke ? {...marke, unberuehrt: r.headers.get('x-hades-edit-revision') === String(marke.stand), revision: r.headers.get('x-hades-revision')} : null;
  }
  /** Kommt ein zweites Fenster zuvor, ist der Name vergeben (409): Dann wird noch einmal gesucht. */
  return async function lege(stueck, versuche = 3) {
    const ziel = await startZiel(stueck, await namen(), kopf);
    if (ziel.wie === 'da') return ziel;
    const r = await hole(ORT + stueck.datei);
    if (!r.ok) throw Error(`„${stueck.titel}“ fehlt in diesem Paket.`);
    const p = await r.json();
    // Beim Ersetzen hebt die Engine die Bearbeitungszahl der Datei selbst um eins (`erhoehe_geaenderten_klangstand`).
    const stand = ziel.wie === 'erneuern' ? ziel.stand + 1 : 0;
    Object.assign(p, {id: `startprojekt:${stueck.kennung}:${crypto.randomUUID()}`, name: ziel.name, editRevision: stand});
    p.extensions = {...p.extensions, startprojekt: {kennung: stueck.kennung, fassung: stueck.fassung, stand}};
    const ab = await hole(adresse({name: ziel.name, erwartet: ziel.revision ?? 'neu'}), {method: 'PUT', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(p)});
    if (ab.status === 409 && versuche > 1) return lege(stueck, versuche - 1);
    if (!ab.ok) throw Error(`„${stueck.titel}“ ließ sich nicht anlegen: ${(await ab.text()).slice(0, 160)}`);
    return ziel;
  };
}

const zahl = v => String(Math.round(v * 10) / 10).replace('.', ',');
/** „134 · 159,4 BPM“, dahinter die Zahl der Fassungen, wenn es mehr als eine ist. */
export const startWort = s => [`${[...new Set(s.muster.map(m => zahl(m.bpm)))].join(' · ')} BPM`, s.muster.length > 1 ? `${s.muster.length} Fassungen` : ''].filter(Boolean).join(' · ');
/** Der ganze Satz am Zeiger: jede Fassung mit ihrem Platz und ihrer Länge. */
export const startSatz = s => `${s.titel}: ${s.muster.map((m, i) => `Muster ${i + 1} ${m.name}, ${m.takte} Takte`).join(' · ')}. ${
  s.muster.some(m => m.doppelzeit) ? `Im Studio stehen ${zahl(s.muster[0].bpm / 2)} BPM, zu hören ist das doppelte Tempo. ` : ''}Öffnet eine eigene Kopie, das Original bleibt.`;

/** Die Gruppe über der eigenen Liste. `oeffnen(stueck)`: ein Griff nach einem Original. */
export function erstelleStartgruppe({oeffnen}) {
  const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className: klasse, textContent: text});
  const bild = typeof document.createElementNS === 'function' ? symbol : null;
  const element = baue('div', 'seq-pw-start'), kopf = baue('button', 'seq-pw-startkopf'), feld = baue('div', 'seq-pw-startfeld');
  element.hidden = true; kopf.type = 'button'; feld.id = 'seq-pw-startfeld'; kopf.setAttribute('aria-controls', feld.id);
  kopf.append(baue('span', '', 'Startprojekte'), baue('span', 'seq-pw-zahl')); if (bild) kopf.append(bild('ab', 14));
  element.append(kopf, feld);
  let stuecke = [], offen = null, suche = '', gesperrt = false, hier = true;
  function zeichne() {
    const treffer = stuecke.filter(s => fundstellen(`${s.titel} ${s.muster.map(m => m.name).join(' ')}`, suche));
    element.hidden = !hier || !treffer.length; feld.hidden = !(suche || (offen ?? true));
    kopf.setAttribute('aria-expanded', String(!feld.hidden)); kopf.children[1].textContent = String(treffer.length);
    feld.replaceChildren(...treffer.map(s => {
      const z = baue('button', 'seq-pw-zeile seq-pw-startzeile'); z.type = 'button'; z.dataset.start = s.kennung; z.title = startSatz(s);
      if (bild) z.append(bild('spiel', 12));
      z.append(baue('span', 'seq-pw-name', s.titel), baue('span', 'seq-pw-zeit', startWort(s)));
      return z;
    }));
    return treffer;
  }
  kopf.addEventListener('click', () => { offen = !(offen ?? true); zeichne(); });
  feld.addEventListener('click', e => {
    const s = gesperrt ? null : stuecke.find(x => x.kennung === e.target.closest?.('.seq-pw-startzeile')?.dataset.start);
    if (s) oeffnen(s);
  });
  return {
    element,
    setze(neue) { stuecke = neue; zeichne(); },
    /** Wie viele eigene Stücke es gibt; entscheidet einmal, ob die Gruppe offen beginnt. */
    eigene(anzahl) { if (offen === null) { offen = anzahl <= VIELE; zeichne(); } },
    /** Für die Wege, die zu den Startprojekten führen: aufgeklappt, die erste Zeile hat den Fokus. */
    zeige() { offen = true; zeichne(); feld.children[0]?.focus?.({preventScroll: true}); },
    suche(text) { suche = text; return zeichne(); },
    sperren(an) { gesperrt = an; },
    /** Geräte gibt es nur im globalen Sequenzer: An einem Deck steht die Gruppe nicht da. */
    global(an) { if (an !== hier) { hier = an; zeichne(); } },
  };
}
