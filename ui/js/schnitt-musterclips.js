/**
 * Musterclips auf der Zeitachse der Schnittfläche.
 *
 * Die Fläche selbst hält nur Audio: Ihre Sicht (`export_cut_v2`) zeigt die Audiospuren des Hauptarrangements, und ein
 * Musterclip liegt auf einer Instrumentenspur, oft in einem Abschnitt. Er ist deshalb kein Clip der Fläche und wird hier
 * auch keiner — er bekommt eine eigene, lesende Zeile unter den Spuren, auf derselben Zeitachse (`--takt`), mit
 * Kachel, Verweis auf das Muster und sichtbaren Schleifengrenzen.
 */
import { zeitBeats, ebeneKindPfad } from './schnitt-ebenen-modell.js';

/** Wie tief gelesen wird — dieselbe Grenze wie bei den Abschnitten. */
export const MUSTER_TIEFE_MAX = 4;
/** Wie viele Ebenen höchstens gelesen werden, bevor die Zeile „nicht alles gelesen“ sagt. */
export const MUSTER_ANFRAGEN_MAX = 48;
const NOTEN_MAX = 256;
/** Wie viele Schleifendurchläufe eine Kachel höchstens zählt (ein Muster aus einem Tick wäre sonst eine Endlosschleife). */
const RUNDEN_MAX = 4096;
const EPS = 1e-9;

/**
 * Wo die Schleife eines Musterclips im sichtbaren Fenster neu anfängt — in Beats, Projektzeit.
 *
 * @param {{start:number, von:number, bis:number, phase:number, fenster:number, schleife:boolean}} c
 * @returns {{marken:number[], runden:number, stillAb:number|null}} `marken`: Grenzen innerhalb des Fensters (ohne Rand),
 *   `runden`: angeschnittene Durchläufe, `stillAb`: wo ein Clip ohne Schleife über das Musterende hinausreicht.
 */
export function musterSchleife({ start, von, bis, phase, fenster, schleife }) {
  const marken = [];
  if (!(fenster > 0) || !(bis > von)) return { marken, runden: 0, stillAb: null };
  let runden = 0;
  let k = 0;
  for (let t = start - phase; t < bis - EPS && k < RUNDEN_MAX; t += fenster, k += 1) {
    if (t + fenster > von + EPS) runden += 1;
    if (t > von + EPS) marken.push(t);
    if (!schleife) {
      const ende = t + fenster;
      return { marken, runden, stillAb: ende < bis - EPS ? Math.max(ende, von) : null };
    }
  }
  return { marken, runden, stillAb: null };
}

/** Die Noten eines Durchlaufs, in Projektzeit (Beats) und auf das Fenster beschnitten. */
function notenStriche(muster, ppq, c) {
  const noten = Array.isArray(muster?.notes) ? muster.notes : [];
  if (!noten.length || !(c.fenster > 0)) return [];
  const striche = [];
  const grenze = c.schleife ? RUNDEN_MAX : 1;
  for (let anfang = c.start - c.phase, k = 0; anfang < c.bis - EPS && k < grenze; anfang += c.fenster, k += 1) {
    if (anfang + c.fenster <= c.von + EPS) continue;
    for (const n of noten) {
      if (striche.length >= NOTEN_MAX) return striche;
      let s;
      let d;
      try { s = zeitBeats(n.start, ppq); d = zeitBeats(n.duration, ppq); } catch { continue; }
      if (s < c.offset - EPS || s >= c.offset + c.fenster - EPS) continue;
      const von = anfang + (s - c.offset);
      const bis = Math.min(von + Math.max(d, 0), anfang + c.fenster);
      const a = Math.max(von, c.von);
      const b = Math.min(bis, c.bis);
      if (b > a + EPS) striche.push({ von: a, bis: b, tonhoehe: Number(n.pitch) || 0 });
    }
  }
  return striche;
}

/**
 * Liest alle Musterclips eines gesicherten Projekts, Ebene für Ebene, mit ihrer Lage in Projektzeit.
 *
 * @param {(pfad: object[]) => Promise<{revision?: string, daten: object}>} lesen die Ebenensicht der Engine
 * @returns {Promise<{clips: object[], spuren: {id: string, name: string}[], abgeschnitten: boolean, anfragen: number}>}
 */
export async function sammleMusterclips(lesen, { tiefe = MUSTER_TIEFE_MAX, anfragen = MUSTER_ANFRAGEN_MAX } = {}) {
  const clips = [];
  const spuren = new Map();
  let gestellt = 0;
  let abgeschnitten = false;
  async function besuche(pfad, ebenen) {
    if (gestellt >= anfragen) { abgeschnitten = true; return; }
    gestellt += 1;
    const antwort = await lesen(pfad);
    const d = antwort?.daten;
    if (!d || !Array.isArray(d.clips) || !Number.isInteger(d.ppq) || d.ppq <= 0) throw Error('Die Engine hat keine vollständige Ebenensicht bestätigt.');
    const B = (t) => zeitBeats(t, d.ppq);
    const muster = new Map((Array.isArray(d.muster) ? d.muster : []).map((m) => [m.id, m]));
    const spurName = new Map((Array.isArray(d.spuren) ? d.spuren : []).map((s) => [s.id, s.name]));
    for (const c of d.clips) {
      if (c?.quellart === 'pattern') {
        const f = c.globalesFenster;
        if (!f) continue;
        const m = muster.get(c.quelle) ?? null;
        const inhalt = c.content ?? {};
        const offset = inhalt.offset ? B(inhalt.offset) : 0;
        const schleife = inhalt.loopLength != null;
        const laenge = m?.length ? B(m.length) : B(c.duration);
        const lage = {
          id: c.id,
          name: c.name || m?.name || c.quelle,
          trackId: c.trackId,
          musterId: c.quelle,
          musterName: m?.name || c.quelle,
          pfad: pfad.map((p) => ({ ...p })),
          ebenen: [...ebenen],
          start: B(c.globalStart ?? f.start),
          von: B(f.start),
          bis: B(f.ende),
          offset,
          phase: inhalt.phase ? B(inhalt.phase) : 0,
          fenster: schleife ? B(inhalt.loopLength) : Math.max(0, laenge - offset),
          schleife,
          verweise: Number.isInteger(c.direkteVerweise) ? c.direkteVerweise : 1,
        };
        const runde = musterSchleife(lage);
        lage.marken = runde.marken;
        lage.runden = runde.runden;
        lage.stillAb = runde.stillAb;
        lage.noten = notenStriche(m, d.ppq, lage);
        clips.push(lage);
        if (!spuren.has(c.trackId)) spuren.set(c.trackId, spurName.get(c.trackId) || 'Instrumentenspur');
      } else if (c?.quellart === 'arrangement' && c.globalesFenster && pfad.length < tiefe) {
        const wiederholungen = Number.isInteger(c.content?.repeats) ? c.content.repeats : 1;
        for (let w = 0; w < wiederholungen; w += 1) {
          if (gestellt >= anfragen) { abgeschnitten = true; break; }
          const name = (c.name || 'Abschnitt') + (wiederholungen > 1 ? ` (${w + 1}.)` : '');
          await besuche(ebeneKindPfad(pfad, c, w), [...ebenen, name]);
        }
      }
    }
  }
  await besuche([], []);
  clips.sort((a, b) => a.von - b.von);
  return { clips, spuren: [...spuren].map(([id, name]) => ({ id, name })), abgeschnitten, anfragen: gestellt };
}

const zahl = (x) => x.toLocaleString('de-DE', { maximumFractionDigits: 2 });
const takt = (beats, jeTakt) => `calc(${beats / jeTakt} * var(--takt))`;

/** Der Satz, den eine Kachel vorliest und den die Standzeile nach einem Klick nennt. */
export function musterclipSatz(c, jeTakt = 4) {
  const verweis = c.verweise > 1 ? `mit ${c.verweise} Verweisen auf dieselbe Quelle verknüpft` : 'einzige Instanz dieser Quelle';
  const schleife = c.schleife
    ? `Schleife ${zahl(c.fenster)} Beats, ${c.runden} ${c.runden === 1 ? 'Durchlauf' : 'Durchläufe'}`
    : (c.stillAb !== null ? 'ohne Schleife, das Muster endet vor dem Clip' : 'ohne Schleife');
  const ort = c.ebenen.length ? `, in ${c.ebenen.join(' › ')}` : '';
  return `Musterclip „${c.name}“ — Muster „${c.musterName}“, ${verweis}, ${schleife}, Takt ${zahl(c.von / jeTakt + 1)} bis ${zahl(c.bis / jeTakt + 1)}${ort}.`;
}

/**
 * Baut die lesenden Musterzeilen: je Instrumentenspur eine Zeile aus Kopf und Bahn, die Kacheln absolut auf `--takt`.
 *
 * @param {{clips: object[], spuren: {id:string,name:string}[], abgeschnitten: boolean}|null} lage
 * @param {number} taktZahl die Breite der Fläche in Takten
 * @param {{jeTakt?: number, oeffnen?: (c: object) => void, melden?: (satz: string) => void}} haken
 * @returns {HTMLElement[]}
 */
export function baueMusterspuren(lage, taktZahl, { jeTakt = 4, oeffnen = () => {}, melden = () => {} } = {}) {
  if (!lage || !Array.isArray(lage.clips) || !lage.clips.length) return [];
  const zeilen = [];
  for (const [i, spur] of lage.spuren.entries()) {
    const eigene = lage.clips.filter((c) => c.trackId === spur.id);
    if (!eigene.length) continue;
    const zeile = document.createElement('div');
    zeile.className = 'schnitt-musterspur';
    zeile.dataset.musterspur = spur.id;
    zeile.setAttribute('role', 'group');
    zeile.setAttribute('aria-label', `Musterclips auf ${spur.name} — nur lesen, bearbeitet in „Abschnitte & Muster“`);
    const kopf = document.createElement('div');
    kopf.className = 'schnitt-musterspur-kopf';
    const marke = document.createElement('span');
    marke.className = 'schnitt-musterspur-marke';
    marke.textContent = 'Muster';
    const name = document.createElement('span');
    name.className = 'schnitt-musterspur-name';
    name.textContent = spur.name;
    const hinweis = document.createElement('span');
    hinweis.className = 'schnitt-musterspur-hinweis';
    hinweis.textContent = i === 0 && lage.abgeschnitten ? 'nicht alle Ebenen gelesen' : 'nur lesen';
    kopf.append(marke, name, hinweis);
    const bahn = document.createElement('div');
    bahn.className = 'schnitt-musterspur-bahn';
    const ende = Math.max(...eigene.map((c) => c.bis)) / jeTakt;
    bahn.style.width = `calc(${Math.max(taktZahl, Math.ceil(ende))} * var(--takt))`;
    for (const c of eigene) bahn.append(baueKachel(c, jeTakt, oeffnen, melden));
    zeile.append(kopf, bahn);
    zeilen.push(zeile);
  }
  if (zeilen.length && lage.abgeschnitten) zeilen[0].dataset.abgeschnitten = 'true';
  return zeilen;
}

function baueKachel(c, jeTakt, oeffnen, melden) {
  const k = document.createElement('button');
  k.type = 'button';
  k.className = 'schnitt-musterclip';
  k.dataset.musterclip = c.id;
  k.dataset.muster = c.musterId;
  k.dataset.schleife = String(c.schleife);
  k.dataset.runden = String(c.runden);
  k.dataset.verweise = String(c.verweise);
  k.style.left = takt(c.von, jeTakt);
  k.style.width = takt(c.bis - c.von, jeTakt);
  const satz = musterclipSatz(c, jeTakt);
  k.setAttribute('aria-label', satz + ' Öffnet „Abschnitte & Muster“ an dieser Stelle.');
  const rel = (beats) => takt(beats - c.von, jeTakt);
  // Die Noten zuerst: Sie liegen unter Beschriftung und Schleifengrenzen.
  if (c.noten.length) {
    const tief = Math.min(...c.noten.map((n) => n.tonhoehe));
    const hoch = Math.max(...c.noten.map((n) => n.tonhoehe));
    const spanne = Math.max(1, hoch - tief);
    for (const n of c.noten) {
      const s = document.createElement('span');
      s.className = 'schnitt-musterclip-note';
      s.setAttribute('aria-hidden', 'true');
      s.style.left = rel(n.von);
      s.style.width = takt(n.bis - n.von, jeTakt);
      s.style.setProperty('--hoehe-anteil', String((hoch - n.tonhoehe) / spanne));
      k.append(s);
    }
  }
  if (c.stillAb !== null) {
    const still = document.createElement('span');
    still.className = 'schnitt-musterclip-still';
    still.setAttribute('aria-hidden', 'true');
    still.style.left = rel(c.stillAb);
    k.append(still);
  }
  for (const m of c.marken) {
    const r = document.createElement('span');
    r.className = 'schnitt-musterclip-runde';
    r.setAttribute('aria-hidden', 'true');
    r.style.left = rel(m);
    k.append(r);
  }
  const text = document.createElement('span');
  text.className = 'schnitt-musterclip-text';
  text.setAttribute('aria-hidden', 'true');
  const titel = document.createElement('span');
  titel.className = 'schnitt-musterclip-name';
  titel.textContent = c.name;
  const ref = document.createElement('span');
  ref.className = 'schnitt-musterclip-ref';
  ref.textContent = `♪ ${c.musterName}` + (c.verweise > 1 ? ` · ⇄ ${c.verweise}` : ' · einzeln');
  const schleife = document.createElement('span');
  schleife.className = 'schnitt-musterclip-schleife';
  schleife.textContent = c.schleife ? `↻ ${zahl(c.fenster)} Beats × ${c.runden}` : 'ohne Schleife';
  text.append(titel, ref, schleife);
  k.append(text);
  k.addEventListener('click', () => { melden(satz); oeffnen(c); });
  k.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    e.stopPropagation();
    melden(satz);
    oeffnen(c);
  });
  return k;
}
