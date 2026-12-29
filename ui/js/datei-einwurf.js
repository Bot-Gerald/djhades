// Dateien aus dem Explorer auf die Oberfläche ziehen.
//
// Wer eine Datei gebrauchen kann, meldet seine Fläche mit `nimmtDateien` an.
import { dateiUmgebung, macheLadbar, pruefeOrte, waehleDatei } from './datei-oeffnen.js';
import { symbol } from './symbole.js';

export const ENDUNGEN = Object.freeze(['mp3', 'wav', 'flac', 'ogg', 'oga', 'm4a', 'mp4', 'aac', 'aiff', 'aif']);
const NUR_EINE = 'Nur eine Datei auf einmal', FALSCH = 'Dieses Format lädt DJ Hades nicht', MIDI = 'MIDI gehört in den Reiter Ideen';
const ORDNER = 'Ein Ordner gehört in die Bibliothek', FLUECHTIG = 'Erst auf dem Rechner speichern: Sie liegt nur kurz bereit', BESTAETIGEN = 'Im Dateifenster bestätigen …', EINZELN = 'Im Browser geht nur eine Datei auf einmal';
const OHNE_ORT = 'Der Ort der Datei ist nicht bekannt. Zieh sie einzeln hierher.';

/** So lange antwortet das Fenster höchstens; danach fragt das Dateifenster. */
const FENSTER_MS = 3000;
/** Bleibt der Zeiger still, meldet der Browser den Zug trotzdem weiter. Kommt so lange nichts, ist er vorbei. */
const STILL_MS = 1200;
/** Schneller da, als man lesen kann: Erst danach steht „wird geladen“, und auch das nicht ewig. So lange steht eine Absage. */
const WARTE_MS = 250, LADEN_MS = 30000, SATZ_MS = 4500;

const ziele = new WeakMap();

/**
 * Meldet eine Fläche an, auf die man Dateien aus dem Explorer legen kann; der Rückgabewert meldet sie ab.
 *
 * @param {Element} flaeche
 * @param {{
 *   wort: (stelle: Element) => string | { nein: string } | null,
 *   nimm: (stelle: Element) => (datei: { pfad: string, name: string, eigene: true }) => void | Promise<void>,
 *   stelle?: (e: DragEvent) => Element | null,
 *   rahmen?: (stelle: Element) => { left: number, top: number, width: number, height: number },
 *   leuchte?: (stelle: Element, an: boolean) => void,
 *   sammelt?: boolean,
 * }} ziel `wort` sagt, was beim Loslassen geschähe, `nein`, warum es hier nicht geht, `null`: hier ist nichts. `nimm` wird beim
 *   Loslassen gefragt und gibt den Weg für die Datei zurück; er weiß noch, wofür sie fiel, wenn sie Sekunden später da ist. Sein
 *   Fehler wird zum Satz an der Stelle. `stelle` ist der Teil der Fläche unter der Hand, `rahmen` sein Umriss. `leuchte`: Die
 *   Fläche zeigt selbst, dass sie gemeint ist. `sammelt`: Sie nimmt viele Dateien und auch Ordner; ihr Weg bekommt dann die
 *   Pfade und die Zahl derer, die übrig blieben.
 */
export function nimmtDateien(flaeche, ziel) {
  ziele.set(flaeche, ziel);
  return () => { if (ziele.get(flaeche) === ziel) ziele.delete(flaeche); };
}

/** Gibt der Fläche um `el` eine Datei, als wäre sie dort gefallen; `false`, wenn da keine Fläche ist. */
export function gibDatei(el, datei) {
  while (el && !ziele.has(el)) el = el.parentElement;
  if (!el) return false;
  void ziele.get(el).nimm(el)(datei);
  return true;
}

const endung = (name) => /\.([^.\\/]+)$/.exec(name)?.[1].toLowerCase() ?? '';
const istTon = (name) => ENDUNGEN.includes(endung(name));

/** So weit neben der Hand steht das Wort in einer flachen Zeile: Am Zeiger hängt das Ziehbild von Windows (px). */
const NEBEN = 64;

/** Das Schild: der Umriss der Stelle unter der Hand und darin, was dort geschieht. */
function baueSchild(dokument) {
  const neu = (tag, klasse) => Object.assign(dokument.createElement(tag), { className: klasse });
  const element = neu('div', 'datei-schild'), wort = neu('span', 'datei-schild-wort'), text = neu('span', '');
  const zeichen = { ja: symbol('ablage', 16), nein: symbol('warnung', 16) };
  let breite = 0;
  element.hidden = true;
  element.setAttribute('role', 'status');
  element.append(wort);
  dokument.body.append(element);
  return {
    /** `art`: `ja` leuchtet, `nein` strichelt, `satz` steht ohne Umriss da. `x` ist die Stelle der Hand. */
    zeige(art, satz, { left, top, width, height, x }, gut = art === 'ja') {
      const flach = height < 48, bild = zeichen[gut ? 'ja' : 'nein'], anders = element.hidden || text.textContent !== satz;
      Object.assign(element.dataset, { art, flach: String(flach) });
      if (wort.firstChild !== bild) wort.replaceChildren(bild, text);
      if (text.textContent !== satz) text.textContent = satz;
      Object.assign(element.style, { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` });
      element.hidden = false;
      if (anders) breite = wort.offsetWidth;
      const rechts = x - left + NEBEN;
      wort.style.marginLeft = !flach ? '' : `${Math.max(8, rechts + breite + 8 <= width ? rechts : rechts - 2 * NEBEN - breite)}px`;
    },
    weg() { element.hidden = true; },
  };
}

/** Ob diese Seite im eigenen Fenster steht, das die Orte kennt; im Browser weiß sie niemand. */
const imEigenen = (webview) => typeof webview?.postMessageWithAdditionalObjects === 'function';

/** Fragt das eigene Fenster, wo die Dateien liegen. Welche es nicht nennen kann, fehlen in der Antwort. */
function orteVomFenster(webview, nr, dateien) {
  if (!imEigenen(webview)) return Promise.resolve([]);
  return new Promise((fertig) => {
    const hoerer = (e) => { if (e.data?.type === 'hadesEinwurf' && e.data.nr === nr) ende(e.data.pfade); };
    const uhr = setTimeout(() => ende([]), FENSTER_MS);
    function ende(pfade) {
      clearTimeout(uhr);
      webview.removeEventListener('message', hoerer);
      fertig(pfade?.length === dateien.length ? pfade.filter(Boolean) : []);
    }
    webview.addEventListener('message', hoerer);
    // Lehnt die Brücke die Dateien ab, ist das dasselbe wie keine Antwort.
    try { webview.postMessageWithAdditionalObjects({ type: 'hadesEinwurf', nr }, dateien); } catch { ende([]); }
  });
}

/** Hört auf jeden Dateizug über dieser Seite. Einmal je Seite; ohne angemeldete Flächen schützt es nur vor dem Fehlwurf. */
export function ruesteEinwurf({ fenster = window, dokument = document, webview = globalThis.chrome?.webview, umgebung = {} } = {}) {
  const u = dateiUmgebung(umgebung), schild = baueSchild(dokument);
  /** Die Stelle unter der Hand. @type {{ ziel: object, stelle: Element, x: number, wort: string, geht: boolean } | null} */
  let hier = null, zieht = false, stillUhr = 0, satzUhr = 0, nr = 0;

  function rahmenVon({ ziel, stelle, x }) {
    const { left, top, width, height } = (ziel.rahmen ?? ((s) => s.getBoundingClientRect()))(stelle);
    return { left, top, width, height, x };
  }
  const dateienIn = (e) => [...e.dataTransfer.items].filter((i) => i.kind === 'file');
  function finde(e) {
    const viele = dateienIn(e).length > 1;
    for (let el = e.target; el; el = el.parentElement) {
      const ziel = ziele.get(el), stelle = ziel && (ziel.stelle ? ziel.stelle(e) : el);
      const wort = stelle && (viele && !ziel.sammelt ? { nein: NUR_EINE } : ziel.wort(stelle));
      if (wort) return { ziel, stelle, x: e.clientX, wort: wort.nein ?? wort, geht: wort.nein === undefined };
    }
    return null;
  }
  function zeige(neu) {
    if (hier?.geht && !(neu?.geht && neu.stelle === hier.stelle)) hier.ziel.leuchte?.(hier.stelle, false);
    if (neu?.geht && !(hier?.geht && neu.stelle === hier.stelle)) neu.ziel.leuchte?.(neu.stelle, true);
    hier = neu;
    clearTimeout(satzUhr);
    if (!neu || (neu.geht && neu.ziel.leuchte)) schild.weg(); else schild.zeige(neu.geht ? 'ja' : 'nein', neu.wort, rahmenVon(neu));
  }
  function vorbei() {
    if (!zieht) return;
    zieht = false;
    clearTimeout(stillUhr);
    zeige(null);
    dokument.body.classList.remove('wirft');
  }
  function sage(satz, rahmen, gut = false, ms = SATZ_MS) {
    clearTimeout(satzUhr);
    schild.zeige('satz', satz, rahmen, gut);
    if (ms) satzUhr = setTimeout(schild.weg, ms);
  }

  const traegt = (e, art) => Boolean(e.dataTransfer?.types?.includes(art));
  // Wer den Zug selbst nimmt (MIDI in den Ideen), hat ihn schon angehalten.
  const dateizug = (e) => !e.defaultPrevented && traegt(e, 'Files');
  /** In ein Textfeld darf man ihn ziehen. */
  const linkzug = (e) => traegt(e, 'text/uri-list') && !e.target?.closest?.('input, textarea');
  fenster.addEventListener('dragover', (e) => {
    if (!dateizug(e)) {
      vorbei();
      if (!e.defaultPrevented && linkzug(e)) { e.preventDefault(); e.dataTransfer.dropEffect = 'none'; }
      return;
    }
    e.preventDefault();
    const neu = finde(e);
    e.dataTransfer.dropEffect = neu?.geht ? 'copy' : 'none';
    // Dieselben Umrisse an den Decks wie bei einem Titel aus der Bibliothek.
    if (!zieht) dokument.body.classList.add('wirft');
    zieht = true;
    zeige(neu);
    clearTimeout(stillUhr);
    stillUhr = setTimeout(vorbei, STILL_MS);
  });
  // Ohne Nachfolger verlässt der Zug das Fenster oder ist abgebrochen.
  fenster.addEventListener('dragleave', (e) => { if (!e.relatedTarget) vorbei(); });
  fenster.addEventListener('drop', (e) => {
    if (!dateizug(e)) { vorbei(); if (linkzug(e)) e.preventDefault(); return; }
    e.preventDefault();
    const da = finde(e);
    // Beides gibt es nur, solange das Ereignis läuft.
    const dateien = [...e.dataTransfer.files], ordner = dateienIn(e).map((i) => i.webkitGetAsEntry?.()?.isDirectory === true);
    vorbei();
    if (da?.geht) void nimm(da, dateien.map((d, i) => ({ d, ordner: ordner[i] === true })));
  });

  async function nimm(da, gefallen) {
    const { ziel, stelle } = da, rahmen = rahmenVon(da), weiter = ziel.nimm(stelle);
    const gut = gefallen.filter(({ d, ordner }) => (ordner ? ziel.sammelt : istTon(d.name)));
    if (!gut.length) {
      sage(gefallen.some((x) => x.ordner) ? ORDNER : gefallen.every(({ d }) => ['mid', 'midi'].includes(endung(d.name))) ? MIDI : FALSCH, rahmen);
      return;
    }
    const uhr = setTimeout(() => sage(gut.length > 1 ? `${gut.length} Dateien werden geladen …` : `„${gut[0].d.name}“ wird geladen …`, rahmen, true, LADEN_MS), WARTE_MS);
    try {
      const orte = await orteVon(gut, uhr, rahmen);
      if (orte.some((o) => o.fluechtig)) throw Error(FLUECHTIG);
      if (orte.length) await (ziel.sammelt ? weiter(orte.map((o) => o.pfad), gefallen.length - orte.length) : weiter(await macheLadbar(u, orte[0])));
      clearTimeout(uhr);
      schild.weg();
    } catch (fehler) {
      clearTimeout(uhr);
      sage(fehler?.message ?? String(fehler), rahmen);
    }
  }
  /** Die Orte der Dateien samt der Auskunft, ob die Engine sie öffnen darf. */
  async function orteVon(gut, uhr, rahmen) {
    const pfade = await orteVomFenster(webview, ++nr, gut.map(({ d }) => d));
    if (pfade.length) return pruefeOrte(u, pfade);
    clearTimeout(uhr);
    if (gut.length > 1) throw Error(imEigenen(webview) ? OHNE_ORT : EINZELN);
    sage(BESTAETIGEN, rahmen, true, 0);
    const wahl = await waehleDatei(u, gut[0].ordner ? 'ordner' : 'audio', gut[0].d.name);
    return wahl ? [wahl] : [];
  }
}
