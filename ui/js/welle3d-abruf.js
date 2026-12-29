// Der Abrufer der 3D-Ansicht eines Decks: holt das Spektrum Stück für Stück von `/spektrogramm`.
//
// Rein: Alles, was die Welt berührt (Abruf, Sperre, Warten, Uhr, Sichtbarkeit, Verbindung, Haushalt der Engine),
// kommt als `umwelt` herein — so läuft er im Test mit Fakes und auf der Seite mit `fetch` und `navigator.locks`.
import { anfrageUrl, fehlerArt, liesHsg1, naechstesStueck, pruefeAntwort } from './welle3d-daten.js';

export const PAUSE_HINTERGRUND_MS = 250, RUHE_NACH_FREMDEM_LADEN_MS = 1500, ZEITLIMIT_MS = 30000,
  WARTEND_SCHRITT_MS = 100, WARTEND_MAX_MS = 10000, VOLL_START_MS = 250, VOLL_MAX_MS = 4000;

/** Nach einem Absturz der Analyse (500) einmal nach 5 s, nach einem anderen Nein (422) einmal nach 1 s. */
const KAPUTT_PAUSE_MS = 5000, ANDERS_PAUSE_MS = 1000, BELEGT_PAUSE_MS = 2000, NETZ_PAUSE_MS = 1000;
/** Eine Antwort, die nicht passt, und jedes andere Nein bekommen zwei Versuche; ohne Netz drei. */
const VERSUCHE_ABWEICHUNG = 2, VERSUCHE_NETZ = 3;

/**
 * Ein Abrufer für eine Seite.
 *
 * `umwelt = { hole(url, signal) → Promise<{status, text, puffer, fassung}> (status 0 ohne Antwort),
 * sperre(signal, arbeit) → Promise (Ergebnis der Arbeit), warte(ms, signal) → Promise, jetzt() → ms,
 * zufall() → [0, 1), sichtbar(), verbunden(), analyseWartend() → Zahl|null, fremdGeladenUm() → ms|null, melde(e) }`.
 *
 * Meldungen: `{art: 'stueck', nr, bild}` (bild aus `liesHsg1`), `{art: 'kaputt', nr, grund}` (Stand 3),
 * `{art: 'geaendert'}`, `{art: 'kuerzer', nr, letzterFrame}`, `{art: 'unlesbar', text}` — die drei enden den Lauf —,
 * `{art: 'belegt', text}` (einmal je Lauf, der Satz der Engine) und `{art: 'stand', abruf, anfragen, abrufMax}`.
 *
 * @returns {{starte: Function, stoppe: Function, anstossen: Function, setzeFokus: Function, stand: Function}}
 */
export function erzeugeAbrufer(umwelt) {
  let lauf = null;
  let fokus = { kopfS: 0, sicht: null, zielS: null, marken: [] };
  let wecker = null;
  let laufend = 0;
  let anzeige = { abruf: 'frei', anfragen: 0, abrufMax: 0 };

  const aktiv = (l) => l === lauf && !l.signal.aborted;
  const melde = (l, e) => { if (aktiv(l)) umwelt.melde(e); };

  function zeige(l, teil) {
    const neu = { ...anzeige, ...teil };
    if (neu.abruf === anzeige.abruf && neu.anfragen === anzeige.anfragen && neu.abrufMax === anzeige.abrufMax) return;
    if (!aktiv(l)) return;
    anzeige = neu;
    umwelt.melde({ art: 'stand', ...anzeige });
  }

  function wecke() {
    const w = wecker;
    wecker = null;
    if (w) w();
  }

  /** Warten, bis `ms` um sind (oder, ohne `ms`, unbegrenzt), der Lauf endet oder — wenn `weckbar` — jemand anstößt. */
  function warte(l, ms, weckbar) {
    return new Promise((fertig) => {
      if (l.signal.aborted) { fertig(); return; }
      const ac = ms === undefined ? null : new AbortController();
      let erledigt = false;
      const ende = () => {
        if (erledigt) return;
        erledigt = true;
        l.signal.removeEventListener('abort', ende);
        if (wecker === ende) wecker = null;
        ac?.abort();
        fertig();
      };
      l.signal.addEventListener('abort', ende);
      if (weckbar) wecker = ende;
      if (ac) {
        try {
          Promise.resolve(umwelt.warte(ms, ac.signal)).then(ende, ende);
        } catch {
          ende();
        }
      }
    });
  }

  const waehle = (l) => naechstesStueck({
    plan: l.plan, stand: l.stand, kopfS: fokus.kopfS, sicht: fokus.sicht, zielS: fokus.zielS, marken: fokus.marken,
    rate: l.rate,
  });

  /** In der Sperre: neu bewerten, höflich warten, abrufen. */
  async function holeStueck(l, wahl) {
    const neu = waehle(l);
    if (!neu || (wahl.vordergrund && !neu.vordergrund)) return { art: 'neu' };
    let gewartet = 0;
    while ((umwelt.analyseWartend() ?? 0) > 0 && gewartet < WARTEND_MAX_MS) {
      await warte(l, WARTEND_SCHRITT_MS, false);
      if (l.signal.aborted) return { art: 'ende' };
      gewartet += WARTEND_SCHRITT_MS;
    }
    if (l.signal.aborted) return { art: 'ende' };
    const eintrag = l.plan.eintraege[neu.nr];
    l.stand[neu.nr] = 1;
    laufend += 1;
    zeige(l, { abruf: 'laeuft', anfragen: anzeige.anfragen + 1, abrufMax: Math.max(anzeige.abrufMax, laufend) });
    let antwort;
    try {
      antwort = await umwelt.hole(anfrageUrl(eintrag, { pfad: l.pfad, token: l.token() }), l.signal);
    } catch (e) {
      antwort = { status: 0, text: String(e?.message ?? e) };
    } finally {
      laufend -= 1;
    }
    return { art: 'antwort', nr: neu.nr, eintrag, antwort: antwort ?? { status: 0, text: '' } };
  }

  async function laufe(l) {
    let vollStufe = 0;
    let letztesEnde = -Infinity;
    let belegtGemeldet = false;
    const versuche = new Map();
    const zaehle = (nr) => { const n = (versuche.get(nr) ?? 0) + 1; versuche.set(nr, n); return n; };
    const scheitert = (nr, grund, grenze) => {
      if (zaehle(nr) >= grenze) {
        l.stand[nr] = 3;
        melde(l, { art: 'kaputt', nr, grund });
        return true;
      }
      l.stand[nr] = 0;
      return false;
    };
    const beende = () => { zeige(l, { abruf: 'fehler' }); l.beendet = true; };

    while (!l.signal.aborted) {
      if (!umwelt.verbunden()) { zeige(l, { abruf: 'pause' }); await warte(l, undefined, true); continue; }
      const wahl = waehle(l);
      if (!wahl) { zeige(l, { abruf: 'frei' }); await warte(l, undefined, true); continue; }
      if (!wahl.vordergrund) {
        if (!umwelt.sichtbar()) { zeige(l, { abruf: 'pause' }); await warte(l, undefined, true); continue; }
        const fremd = umwelt.fremdGeladenUm();
        const frei = Math.max(letztesEnde + PAUSE_HINTERGRUND_MS, Number.isFinite(fremd) ? fremd + RUHE_NACH_FREMDEM_LADEN_MS : -Infinity);
        const jetzt = umwelt.jetzt();
        if (jetzt < frei) { zeige(l, { abruf: 'wartet' }); await warte(l, frei - jetzt, true); continue; }
      }
      zeige(l, { abruf: 'wartet' });
      let ergebnis;
      try {
        ergebnis = await umwelt.sperre(l.signal, () => holeStueck(l, wahl));
      } catch {
        ergebnis = { art: 'ende' };
      }
      if (l.signal.aborted) {
        if (ergebnis?.art === 'antwort' && l.stand[ergebnis.nr] === 1) l.stand[ergebnis.nr] = 0;
        return;
      }
      if (!ergebnis || ergebnis.art === 'neu') continue;
      if (ergebnis.art === 'ende') { zeige(l, { abruf: 'pause' }); await warte(l, NETZ_PAUSE_MS, true); continue; }
      letztesEnde = umwelt.jetzt();
      const { nr, eintrag, antwort } = ergebnis;
      const art = fehlerArt(antwort.status, antwort.text, l.fassung, antwort.fassung);
      if (art === 'ok') {
        const bild = liesHsg1(antwort.puffer);
        const abweichung = pruefeAntwort(bild, eintrag, l.rate);
        if (!abweichung) {
          l.stand[nr] = 2;
          if (!l.fassung && antwort.fassung) l.fassung = antwort.fassung;
          vollStufe = 0;
          melde(l, { art: 'stueck', nr, bild });
        } else if (abweichung.grund === 'kuerzer') {
          l.stand[nr] = 0;
          melde(l, { art: 'kuerzer', nr, letzterFrame: abweichung.letzterFrame });
          beende();
          return;
        } else {
          scheitert(nr, abweichung.grund, VERSUCHE_ABWEICHUNG);
        }
      } else if (art === 'geaendert') {
        l.stand[nr] = 0;
        melde(l, { art: 'geaendert' });
        beende();
        return;
      } else if (art === 'unlesbar') {
        l.stand[nr] = 0;
        melde(l, { art: 'unlesbar', text: String(antwort.text ?? '') });
        beende();
        return;
      } else if (art === 'voll') {
        l.stand[nr] = 0;
        zeige(l, { abruf: 'wartet' });
        await warte(l, Math.min(VOLL_START_MS * 2 ** vollStufe, VOLL_MAX_MS) + umwelt.zufall() * 100, false);
        vollStufe += 1;
      } else if (art === 'belegt') {
        l.stand[nr] = 0;
        if (!belegtGemeldet) { belegtGemeldet = true; melde(l, { art: 'belegt', text: String(antwort.text ?? '') }); }
        zeige(l, { abruf: 'wartet' });
        await warte(l, BELEGT_PAUSE_MS, false);
      } else if (art === 'kaputt' || art === 'anders') {
        if (!scheitert(nr, art, VERSUCHE_ABWEICHUNG)) {
          zeige(l, { abruf: 'wartet' });
          await warte(l, art === 'kaputt' ? KAPUTT_PAUSE_MS : ANDERS_PAUSE_MS, false);
        }
      } else if (!scheitert(nr, 'netz', VERSUCHE_NETZ) && umwelt.verbunden()) {
        zeige(l, { abruf: 'wartet' });
        await warte(l, NETZ_PAUSE_MS, true);
      }
    }
  }

  function stoppe() {
    const l = lauf;
    lauf = null;
    if (l) l.controller.abort();
    anzeige = { ...anzeige, abruf: 'frei' };
  }

  return {
    /** `token` ist eine Funktion: je Anfrage frisch. */
    starte({ pfad, token, plan, stand, rate, fassung = null }) {
      stoppe();
      const controller = new AbortController();
      const l = {
        controller, signal: controller.signal, pfad, plan, stand, rate, fassung, beendet: false,
        token: typeof token === 'function' ? token : () => token,
      };
      lauf = l;
      laufe(l).catch(() => { if (aktiv(l)) zeige(l, { abruf: 'fehler' }); });
    },
    stoppe,
    /** Ein ruhender Lauf sieht nach (Verbindung wieder da, Fenster sichtbar, neue Lage). */
    anstossen() { wecke(); },
    /** Wohin die Ansicht gerade schaut; ein ruhender Lauf bewertet danach neu. Ein laufender Abruf läuft zu Ende. */
    setzeFokus({ kopfS, sicht, zielS, marken }) {
      fokus = { kopfS, sicht, zielS, marken };
      wecke();
    },
    /** Für die Diagnose: `abruf` (frei, laeuft, wartet, pause, fehler), gesendete Anfragen, größte Gleichzeitigkeit. */
    stand() { return { ...anzeige, fassung: lauf?.fassung ?? null }; },
  };
}
