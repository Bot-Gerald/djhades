/**
 * Titelgebundene Marken im Schnitt.
 *
 * Die Marke gehört dem Titel, nicht der Schnittspur und nicht dem Clip: Jeder Clip, der aus diesem Titel stammt, zeigt
 * sie an der Stelle der Quelle — `clipStart + Takt(s)` mit Quellversatz, Dehnung und Warp aus derselben Rechnung wie
 * Gitter und Welle (`taktImClip`). Was ausserhalb des hörbaren Ausschnitts liegt, steht nicht da; trimmt oder
 * verschiebt man den Clip, wandert die Marke mit der Quelle, nicht mit der Kachel.
 */

import { titelMarke } from './protocol.js';
import { TITELMARKE_TREFFER_PX, titelmarkeBei, titelmarkenMenueOeffnen } from './titelmarke-menue.js';

/**
 * @param {object} o
 * @param {(befehl: object) => boolean} o.sende Schickt an die Engine; `false`, wenn keine Verbindung steht.
 * @param {() => number} o.naechsteId
 * @param {() => object} o.modell Das aktuelle Modell der Fläche.
 * @param {() => HTMLElement|null} o.flaeche Der Behälter der Spuren.
 * @param {(clip: object, s: number) => number} o.taktImClip Takte ab dem Clipanfang für Sekunde `s` der Quelle.
 * @param {(clip: object, taktImClip: number) => number} o.quelleBei Sekunde der Quelle für Takte ab dem Clipanfang.
 * @param {(takt: number) => void} o.springe Setzt die Einfügestelle (und holt den Kopf).
 * @param {(text: string) => void} o.melde Die Standzeile.
 * @param {(s: number) => string} o.zeit
 */
export function baueSchnittTitelmarken(o) {
  /** pfad → Marken (Liste, auch leer). Fehlt der Pfad, ist er noch nicht gefragt. */
  const marken = new Map();
  /** Auftragsnummer → pfad: Die Antwort wird über die Nummer zugeordnet, nicht über die Schreibweise des Pfads. */
  const offen = new Map();
  /** Auftragsnummern, die nur lesen: Ist die Warteschlange der Engine voll, fragt die Seite sie still noch einmal. */
  const lesend = new Set();
  /** pfad → bisherige Anläufe. */
  const anlaeufe = new Map();
  let deckZeichen = null;

  const frage = (pfad) => {
    if (typeof pfad !== 'string' || !pfad) return;
    if ([...offen.values()].includes(pfad)) return;
    const id = o.naechsteId();
    if (o.sende(titelMarke(id, { pfad }, 'lesen'))) { offen.set(id, pfad); lesend.add(id); }
  };

  const clipVon = (id) => (o.modell()?.clips ?? []).find((c) => c.id === id) ?? null;

  /** Die Marken in einer Kachel, aus dem Gemerkten; fragt, wenn der Titel noch nicht gefragt ist. */
  function zeichneIn(kachel, clip) {
    for (const alt of kachel.querySelectorAll(':scope > .schnitt-titelmarke')) alt.remove();
    if (typeof clip?.pfad !== 'string' || !clip.pfad) return;
    const liste = marken.get(clip.pfad);
    if (!liste) { frage(clip.pfad); return; }
    const laenge = Number(clip.laengeTakte);
    if (!(laenge > 0)) return;
    for (const m of liste) {
      const takt = o.taktImClip(clip, m.s);
      // Nur, was im hörbaren Ausschnitt liegt: davor oder dahinter ist es eine Stelle der Quelle, die der Clip nicht spielt.
      if (!Number.isFinite(takt) || takt < -1e-9 || takt > laenge + 1e-9) continue;
      const strich = document.createElement('div');
      strich.className = 'schnitt-titelmarke';
      strich.setAttribute('aria-hidden', 'true');
      strich.dataset.marke = String(m.id);
      strich.dataset.name = m.name;
      strich.dataset.s = String(m.s);
      strich.dataset.takt = String(clip.startTakt + takt);
      strich.style.setProperty('left', `${(takt / laenge) * 100}%`);
      kachel.append(strich);
    }
  }

  /** Alle sichtbaren Kacheln eines Titels (oder aller) neu bestücken — ohne die Fläche neu zu bauen. */
  function zeichneAlle(nurPfad = null) {
    const f = o.flaeche();
    if (!f) return;
    for (const kachel of f.querySelectorAll('.schnitt-clip[data-clip]')) {
      const clip = clipVon(kachel.dataset.clip);
      if (!clip || (nurPfad !== null && clip.pfad !== nurPfad)) continue;
      if (kachel.dataset.eingefroren === 'true') continue;
      zeichneIn(kachel, clip);
    }
  }

  /** Alles neu fragen (Verbindung, Fokus, eine Änderung im Pult). Das Gemerkte bleibt stehen, bis die Antwort kommt. */
  function allesNeu() {
    const pfade = new Set((o.modell()?.clips ?? []).map((c) => c.pfad).filter((p) => typeof p === 'string' && p));
    for (const p of pfade) frage(p);
  }

  /**
   * Der eine Eingang aus dem Ereignisweg der Seite. `true` nur für die Antwort (oder Absage) auf eine eigene Frage —
   * `hello` (alles neu fragen) und `status` (Marken der Decks geändert?) liest es nur mit und gibt `false`.
   */
  function nimm(ereignis) {
    if (ereignis?.type === 'hello') {
      getrennt();
      allesNeu();
      return false;
    }
    if (ereignis?.type === 'status') {
      status(ereignis.decks);
      return false;
    }
    if (ereignis?.type === 'error') return fehler(ereignis);
    if (ereignis?.type !== 'titelMarken' || !offen.has(ereignis.id)) return false;
    const pfad = offen.get(ereignis.id);
    offen.delete(ereignis.id);
    lesend.delete(ereignis.id);
    anlaeufe.delete(pfad);
    const neu = Array.isArray(ereignis.marken) ? ereignis.marken : [];
    const alt = marken.get(pfad);
    marken.set(pfad, neu);
    if (ereignis.speicherfehler) o.melde(`Titelmarke nicht gespeichert: ${ereignis.speicherfehler}`);
    if (JSON.stringify(alt ?? null) !== JSON.stringify(neu)) zeichneAlle(pfad);
    return true;
  }

  /** Eine abgewiesene Frage gibt ihren Platz frei (sonst bliebe der Titel für immer „unterwegs“). */
  function fehler(ereignis) {
    if (!offen.has(ereignis?.id)) return false;
    const pfad = offen.get(ereignis.id);
    offen.delete(ereignis.id);
    const nurGelesen = lesend.delete(ereignis.id);
    const anlauf = (anlaeufe.get(pfad) ?? 0) + 1;
    if (nurGelesen && anlauf <= 8 && /warteschlange\s*voll/i.test(ereignis.message ?? '')) {
      anlaeufe.set(pfad, anlauf);
      setTimeout(() => frage(pfad), 400 * anlauf);
      return true;
    }
    anlaeufe.delete(pfad);
    if (!marken.has(pfad)) marken.set(pfad, []);
    o.melde(`Titelmarke: ${ereignis.message ?? 'abgewiesen'}`);
    return true;
  }

  /** Nach einem Abriss ist nichts mehr bestätigt; der Aufbau fragt neu. */
  function getrennt() {
    offen.clear();
    lesend.clear();
    anlaeufe.clear();
  }

  /** Der Statusbericht: Ändern sich die Marken eines Decks, hat jemand im Pult gearbeitet — dann neu fragen. */
  function status(decks) {
    if (!Array.isArray(decks)) return;
    let zeichen = '';
    for (const d of decks) {
      const l = d?.titelMarken;
      if (Array.isArray(l) && l.length) zeichen += `${d.id ?? ''}:${l.map((m) => `${m.id},${m.s},${m.name}`).join(';')}|`;
      else zeichen += '-|';
    }
    if (deckZeichen !== null && zeichen !== deckZeichen) allesNeu();
    deckZeichen = zeichen;
  }

  /** Trifft ein Rechtsklick bei `clientX` eine Marke dieser Kachel? */
  function markeBei(kachel, clientX) {
    let beste = null;
    for (const strich of kachel.querySelectorAll(':scope > .schnitt-titelmarke')) {
      const r = strich.getBoundingClientRect();
      const abstand = Math.abs(r.left - clientX);
      if (abstand <= TITELMARKE_TREFFER_PX && (!beste || abstand < beste.abstand)) beste = { strich, abstand };
    }
    return beste?.strich ?? null;
  }

  /**
   * Das Menü an einem Clip: für die getroffene Marke, sonst „setzen“ an der Stelle der Quelle unter dem Zeiger.
   * `takt` ist die Stelle der Fläche (ungerastet), `marke` die getroffene oder `null`.
   */
  function menue(clip, takt, x, y, markeId = null, fokusZurueck = null) {
    if (typeof clip?.pfad !== 'string' || !clip.pfad) return false;
    const liste = marken.get(clip.pfad) ?? [];
    const s = o.quelleBei(clip, takt - clip.startTakt);
    if (!Number.isFinite(s)) return false;
    const getroffen = markeId === null ? null : liste.find((m) => m.id === markeId) ?? titelmarkeBei(liste, s, 0);
    const pfad = clip.pfad;
    const name = clip.name || pfad.split(/[\\/]/).pop();
    titelmarkenMenueOeffnen({
      schluessel: `pfad:${pfad}`,
      kopf: `Titelmarke · gehört dem Titel „${name}“ · erscheint an jedem Clip dieses Titels und auf jedem Deck, auf dem er liegt`,
      marken: liste,
      marke: getroffen,
      s: Math.max(0, s),
      x,
      y,
      tat: (aktion, felder, text) => {
        const id = o.naechsteId();
        if (o.sende(titelMarke(id, { pfad }, aktion, felder))) {
          offen.set(id, pfad);
          o.melde(text);
        } else {
          o.melde('Titelmarke: keine Verbindung zur Engine — nichts geändert');
        }
      },
      zeit: o.zeit,
      springen: getroffen
        ? {
          wort: 'Einfügestelle hierhin',
          tut: () => {
            const t = o.taktImClip(clip, getroffen.s);
            if (Number.isFinite(t)) o.springe(clip.startTakt + t);
          },
        }
        : null,
      hotcue: null,
      fokusZurueck,
    });
    return true;
  }

  return { zeichneIn, zeichneAlle, allesNeu, nimm, fehler, getrennt, status, markeBei, menue, hat: (pfad) => marken.has(pfad) };
}
