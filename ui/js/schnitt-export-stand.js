/**
 * Wem gehört ein Export? — die Zuordnung der Exportkarte, ohne DOM.
 *
 * Warum es diese Datei gibt. Ein Export gehört der Engine, nicht dem Fenster: Er überlebt das Schließen der Karte und ein Neuladen,
 * er lässt sich nur mit einem ausdrücklichen Befehl abbrechen, und jede offene Oberfläche erfährt von ihm (`exportGestartet` … an alle
 * Verbindungen, dazu `status.exporte[]`).
 */

/**
 * Die Phasen des eigenen Exports. Jede ist ein eigener, eindeutiger Zustand der Karte — und jede sagt der Karte einen eigenen Satz.
 * `gesendet`: der Befehl ist hinaus, die Engine hat noch keine Nummer genannt (`exportGestartet` fehlt noch).
 */
export const Phase = Object.freeze({
  GESENDET: 'gesendet',
  LAEUFT: 'laeuft',
  ABBRUCH_GESENDET: 'abbruch-gesendet',
  ABBRUCH_ANGENOMMEN: 'abbruch-angenommen',
  ABGEBROCHEN: 'abgebrochen',
  ZU_SPAET: 'zu-spaet',
  FERTIG: 'fertig',
  FEHLER: 'fehler',
});

const ENDPHASEN = new Set([Phase.ABGEBROCHEN, Phase.ZU_SPAET, Phase.FERTIG, Phase.FEHLER]);

/** Ein leerer Stand: nichts läuft, nichts ist bekannt. */
export function neuerStand() {
  return {
    /** @type {null|{auftrag: number, exportId: number|null, phase: string, anteil: number, abbruchBefehl: number|null,
     *   wollteAbbruch: boolean, hinweis: string}} */
    eigen: null,
    /** @type {Array<{exportId: number, art: string, anteil: number, sitzung: number|null, auftrag: number|null,
     *   abbruch: boolean, abbruchGesendet: boolean}>} */
    fremde: [],
    /** Welche Abbruchbefehle (Befehlsnummer) für welche fremde Nummer hinausgingen. */
    abbruchBefehle: new Map(),
  };
}

/** Ob die Phase eine Endphase ist: Danach gehört dem Auftrag nichts mehr. */
export function istEnde(phase) {
  return ENDPHASEN.has(phase);
}

/** Der eigene Befehl ist hinausgegangen: ab jetzt gehört ihm, was seine Nummer trägt. */
export function eigenerStart(s, auftrag) {
  s.eigen = {
    auftrag, exportId: null, phase: Phase.GESENDET, anteil: 0, abbruchBefehl: null, wollteAbbruch: false, hinweis: '',
  };
}

/** Ob die Karte „Abbrechen“ für den eigenen Export anbieten kann: gebunden, noch kein Abbruch gewünscht, nicht zu Ende. */
export function eigenAbbrechbar(s) {
  return s.eigen !== null && s.eigen.exportId !== null && s.eigen.phase === Phase.LAEUFT;
}

/**
 * Der eigene Abbruch geht hinaus. `befehl` ist die Nummer des Befehls `exportAbbrechen`, auf die die Antwort `exportAbbruch` zielt.
 * Gibt die `exportId` zurück — oder `null`, wenn es nichts abzubrechen gibt.
 */
export function eigenerAbbruch(s, befehl) {
  if (!eigenAbbrechbar(s)) return null;
  s.eigen.phase = Phase.ABBRUCH_GESENDET;
  s.eigen.abbruchBefehl = befehl;
  s.eigen.wollteAbbruch = true;
  s.eigen.hinweis = '';
  return s.eigen.exportId;
}

/** Der eigene Abbruchbefehl ist nicht hinausgegangen: Der Export läuft weiter, und der Wunsch gilt nicht. */
export function eigenerAbbruchZurueck(s) {
  if (s.eigen === null || s.eigen.phase !== Phase.ABBRUCH_GESENDET) return;
  s.eigen.phase = Phase.LAEUFT;
  s.eigen.wollteAbbruch = false;
  s.eigen.abbruchBefehl = null;
}

/** Der Abbruch eines fremden Exports geht hinaus. */
export function fremderAbbruch(s, befehl, exportId) {
  const f = s.fremde.find((x) => x.exportId === exportId);
  if (!f || f.abbruch || f.abbruchGesendet) return false;
  f.abbruchGesendet = true;
  s.abbruchBefehle.set(befehl, exportId);
  return true;
}

/** Der Abbruchbefehl für einen fremden Export ist nicht hinausgegangen. */
export function fremderAbbruchZurueck(s, befehl) {
  const exportId = s.abbruchBefehle.get(befehl);
  s.abbruchBefehle.delete(befehl);
  const f = s.fremde.find((x) => x.exportId === exportId);
  if (f) f.abbruchGesendet = false;
}

/**
 * Die Verbindung ist gerissen. Der Export läuft in der Engine weiter — er gehört keinem Fenster dieser Verbindung mehr, und die neue
 * (neue Sitzung) liest ihn aus `status.exporte[]`, dann als fremden. Was hier gilt, ist nichts mehr bekannt: kein eigener Auftrag, keine
 * fremden Einträge, keine offenen Abbruchbefehle.
 */
export function verbindungGerissen(s) {
  s.eigen = null;
  s.fremde = [];
  s.abbruchBefehle.clear();
}

/** Eine Zahl, die eine Nummer sein kann — sonst `null`. */
function nummer(x) {
  return Number.isInteger(x) && x >= 0 ? x : null;
}

function anteilVon(x) {
  const a = Number(x);
  return Number.isFinite(a) ? Math.max(0, Math.min(1, a)) : 0;
}

function fremdAus(x) {
  return {
    exportId: x.exportId,
    art: typeof x.art === 'string' ? x.art : 'schnitt',
    anteil: anteilVon(x.anteil),
    sitzung: nummer(x.sitzung),
    auftrag: nummer(x.auftrag),
    abbruch: x.abbruch === true,
    abbruchGesendet: false,
  };
}

/**
 * Der eigene Export (gebunden an seine `exportId`) bekommt nur seinen Anteil und den Abbruchstand; alles andere ist fremd, auch ein
 * Export, den dieses Fenster vor einem Neuladen bestellt hat.
 *
 * @param {object} s
 * @param {unknown} exporte `status.exporte` — fehlt, solange nichts läuft
 * @param {number|null} meine die eigene `sessionId`
 */
export function nimmStatus(s, exporte, meine) {
  const liste = Array.isArray(exporte) ? exporte : [];
  const fremde = [];
  for (const x of liste) {
    if (!x || nummer(x.exportId) === null) continue;
    if (s.eigen && s.eigen.exportId === x.exportId) {
      if (!istEnde(s.eigen.phase)) s.eigen.anteil = Math.max(s.eigen.anteil, anteilVon(x.anteil));
      continue;
    }
    // Der Statusbericht kann schneller sein als `exportGestartet`: Der Eintrag des eigenen Befehls bindet auch hier.
    if (s.eigen && s.eigen.exportId === null && !istEnde(s.eigen.phase)
      && meine !== null && x.sitzung === meine && x.auftrag === s.eigen.auftrag) {
      s.eigen.exportId = x.exportId;
      s.eigen.phase = Phase.LAEUFT;
      continue;
    }
    const bisher = s.fremde.find((f) => f.exportId === x.exportId);
    const neu = fremdAus(x);
    if (bisher) neu.abbruchGesendet = bisher.abbruchGesendet && !neu.abbruch;
    fremde.push(neu);
  }
  s.fremde = fremde;
}

/**
 * Ein Ereignis der Engine zu einem Export. Ein Besitzer je Nummer: Was dem eigenen Auftrag gehört, ändert ihn; alles andere ändert
 * nur die Liste der fremden.
 *
 * @param {object} s
 * @param {{type: string}} e das Ereignis
 * @param {number|null} meine die eigene `sessionId`
 * @returns {{eigen: boolean, ende: string|null, hinweis: string|null, fremdEnde: null|{art: string, pfad?: string, message?: string}}}
 * `eigen`: gehörte es dem eigenen Auftrag; `ende`: die Endphase, in die der eigene Export dabei gefallen ist (sonst `null`);
 * `hinweis`: ein Satz zum eigenen Abbruch (`beendet`, `unbekannt`); `fremdEnde`: ein fremder Export ist zu Ende.
 */
export function nimmEreignis(s, e, meine) {
  const ergebnis = { eigen: false, ende: null, hinweis: null, fremdEnde: null };
  const eigen = s.eigen;
  const id = nummer(e?.exportId);
  switch (e?.type) {
    case 'exportGestartet': {
      if (id === null) return ergebnis;
      // Die Bindung: die eigene Sitzung und die `id` des eigenen Befehls. Nicht eines allein — zwei Fenster können dieselbe
      // Befehlsnummer wählen, und eine Sitzung bestellt mehrere Aufträge.
      if (eigen && eigen.exportId === null && !istEnde(eigen.phase)
        && meine !== null && e.sitzung === meine && e.auftrag === eigen.auftrag) {
        eigen.exportId = id;
        eigen.phase = Phase.LAEUFT;
        ergebnis.eigen = true;
        return ergebnis;
      }
      if (!s.fremde.some((f) => f.exportId === id)) {
        s.fremde.push(fremdAus({ ...e, anteil: 0 }));
      }
      return ergebnis;
    }
    case 'exportFortschritt': {
      if (id === null) return ergebnis;
      if (eigen && eigen.exportId === id) {
        if (!istEnde(eigen.phase)) eigen.anteil = Math.max(eigen.anteil, anteilVon(e.anteil));
        ergebnis.eigen = true;
        return ergebnis;
      }
      const f = s.fremde.find((x) => x.exportId === id);
      if (f) f.anteil = Math.max(f.anteil, anteilVon(e.anteil));
      return ergebnis;
    }
    case 'exportFertig':
    case 'exportFehler':
    case 'exportAbgebrochen': {
      if (id === null) return ergebnis;
      if (eigen && eigen.exportId === id) {
        ergebnis.eigen = true;
        if (istEnde(eigen.phase)) return ergebnis;
        if (e.type === 'exportAbgebrochen') {
          if (e.beendet === true) {
            eigen.phase = Phase.ABGEBROCHEN;
            ergebnis.ende = Phase.ABGEBROCHEN;
          } else {
            // Die Quittung: Der Abbruch ist angenommen, die Arbeit läuft aus.
            eigen.phase = Phase.ABBRUCH_ANGENOMMEN;
          }
        } else if (e.type === 'exportFertig') {
          // Zu spät, und die Datei liegt: Ein Abbruchwunsch macht aus einem fertigen Export keinen abgebrochenen.
          eigen.phase = eigen.wollteAbbruch ? Phase.ZU_SPAET : Phase.FERTIG;
          ergebnis.ende = eigen.phase;
        } else {
          eigen.phase = Phase.FEHLER;
          ergebnis.ende = Phase.FEHLER;
        }
        return ergebnis;
      }
      const i = s.fremde.findIndex((x) => x.exportId === id);
      if (e.type === 'exportAbgebrochen' && e.beendet !== true) {
        // Die Quittung eines fremden Abbruchs: Der Eintrag bleibt, mit `abbruch`.
        if (i >= 0) s.fremde[i].abbruch = true;
        return ergebnis;
      }
      if (i >= 0) s.fremde.splice(i, 1);
      ergebnis.fremdEnde = e.type === 'exportFertig'
        ? { art: 'fertig', pfad: typeof e.pfad === 'string' ? e.pfad : '' }
        : (e.type === 'exportFehler'
          ? { art: 'fehler', message: typeof e.message === 'string' ? e.message : '' }
          : { art: 'abgebrochen' });
      return ergebnis;
    }
    case 'exportAbbruch': {
      // Die Antwort auf `exportAbbrechen` — zielt auf die Nummer des Befehls (`id`), nicht auf die des Exports.
      if (eigen && eigen.abbruchBefehl !== null && e.id === eigen.abbruchBefehl) {
        ergebnis.eigen = true;
        if (istEnde(eigen.phase)) return ergebnis;
        if (e.ergebnis === 'angenommen') {
          // Die Quittung `exportAbgebrochen` kann schneller gewesen sein: Eine weitere Phase gilt nicht rückwärts.
          if (eigen.phase === Phase.ABBRUCH_GESENDET) eigen.phase = Phase.ABBRUCH_ANGENOMMEN;
        } else {
          // `beendet` / `unbekannt`: nichts geändert. Der Export läuft weiter (oder ist gleich zu Ende) — ohne Abbruchwunsch.
          eigen.phase = Phase.LAEUFT;
          eigen.wollteAbbruch = false;
          eigen.abbruchBefehl = null;
          ergebnis.hinweis = e.ergebnis === 'beendet'
            ? 'Der Export war schon zu Ende — es wurde nichts abgebrochen'
            : 'Die Engine kennt diesen Export nicht — es wurde nichts abgebrochen';
          eigen.hinweis = ergebnis.hinweis;
        }
        return ergebnis;
      }
      if (s.abbruchBefehle.has(e.id)) {
        const exportId = s.abbruchBefehle.get(e.id);
        s.abbruchBefehle.delete(e.id);
        const f = s.fremde.find((x) => x.exportId === exportId);
        if (f) {
          if (e.ergebnis === 'angenommen') f.abbruch = true;
          else f.abbruchGesendet = false;
        }
        if (e.ergebnis !== 'angenommen') {
          ergebnis.hinweis = e.ergebnis === 'beendet'
            ? 'Der andere Export war schon zu Ende — es wurde nichts abgebrochen'
            : 'Die Engine kennt diesen Export nicht — es wurde nichts abgebrochen';
        }
      }
      return ergebnis;
    }
    default:
      return ergebnis;
  }
}

/**
 * Nach einem Abbruchwunsch sind beide Echos des Abbruchs, nicht eigene Ereignisse: Die Engine schickt der bestellenden Verbindung den
 * Fehler „Export abgebrochen“ unter der Nummer des Befehls (neben dem Ereignis an alle), und ein `schnittFertig` heisst „zu spät, die
 * Datei liegt“. Die Funktion sagt, was die Karte daraus macht. `'echo'`: ein Fehler nach dem Abbruchwunsch — nicht „Rendern
 * fehlgeschlagen“; die Phase ist abgebrochen (oder wird es mit `exportAbgebrochen`).
 *
 * @param {object} s
 * @param {'fertig'|'fehler'} art
 * @returns {'echo'|'zu-spaet'|'fertig'|'fehler'}
 */
export function altesEnde(s, art) {
  const eigen = s.eigen;
  const wollte = eigen !== null && eigen.wollteAbbruch;
  if (art === 'fertig') {
    if (eigen !== null) eigen.phase = wollte ? Phase.ZU_SPAET : Phase.FERTIG;
    return wollte ? 'zu-spaet' : 'fertig';
  }
  if (wollte) {
    // Das Echo des Abbruchs: Der Export ist abgebrochen, ohne Datei.
    if (eigen !== null && !istEnde(eigen.phase)) eigen.phase = Phase.ABGEBROCHEN;
    return 'echo';
  }
  if (eigen !== null) eigen.phase = Phase.FEHLER;
  return 'fehler';
}

/** Eine Zahl mit Tausendertrennung (geschütztes Leerzeichen): „172 800 000“. */
function tausender(n) {
  return String(Math.round(Number(n) || 0)).replace(/\B(?=(\d{3})+(?!\d))/g, ' ');
}

/**
 * Die Zeile unter dem Balken: zwei Zahlen, die verschiedene Dinge zählen, tragen verschiedene Namen.
 *
 * Beim Rechnen der Mischung steht der Fortschritt bei 10 %, und auf der Platte steht noch nichts. Die eine heisst
 * „Fortschritt“, die andere „Frames geschrieben“, und die grosse Zahl hat ihre Tausendertrennung.
 *
 * @param {number} anteil 0 bis 1
 * @param {number|null|undefined} spur `null`/`undefined`: der Gesamtmix
 * @param {number} [frames] schon geschrieben
 * @param {number} [framesGesamt] insgesamt
 * @returns {string}
 */
export function laufzeileText(anteil, spur, frames, framesGesamt) {
  const p = Math.max(0, Math.min(1, Number(anteil) || 0));
  const was = spur === null || spur === undefined ? 'Mischung' : `Spur ${Number(spur) + 1}`;
  const gesamt = Number(framesGesamt) || 0;
  const prozent = `${Math.round(p * 100)} % Fortschritt`;
  if (!(gesamt > 0)) return `${was} — ${prozent}`;
  return `${was} — ${prozent} · ${tausender(frames)} von ${tausender(gesamt)} Frames geschrieben`;
}
