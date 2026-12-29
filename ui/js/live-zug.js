// Zeigen – Hören – Behalten: der gemeinsame Baustein jedes stetigen Reglers.
//
// Zeigen macht der Regler selbst, synchron im Ereignis.
import { beobachteEreignisse } from './websocket.js';
import { neueId } from './protocol.js';

/** So lange nach dem letzten Griff gilt ein Regler noch als gehalten. */
export const NACHLAUF_MS = 300;
/** Abstand, nach dem ein verworfener Befehl des Endes noch einmal geht. */
export const ENDE_WIEDERHOLEN_MS = 50;
/** So oft geht der Befehl des Endes höchstens. */
export const ENDE_VERSUCHE = 5;
/** So oft wird ein verworfener letzter Live-Wert höchstens nachgeholt, wenn kein neuerer kommt. */
export const LIVE_NACHHOLEN = 3;
export const ZUG_VERFALL_MS = 2000;
/** Offene Befehle, deren Antwort noch aussteht (gedeckelt: Antworten kommen in Millisekunden). */
const OFFEN_MAX = 512;

const uhr = () => (typeof performance !== 'undefined' ? performance.now() : Date.now());
const bildPlanen = (fn) => (typeof requestAnimationFrame === 'function' ? requestAnimationFrame(fn) : setTimeout(fn, 16));

/** Element → Zeitpunkt, bis zu dem es gehalten ist (`Infinity`, solange die Hand greift). */
const haende = new WeakMap();
/** Elemente, an denen die Hand gerade greift, und das späteste Ende eines Nachlaufs — für `handIrgendwo`. */
const griffe = new Set();
let nachlaufBis = -Infinity;

/** Die Hand greift (Zeiger unten, Zug begonnen): gehalten, bis `lasse` kommt. */
export function greife(element) {
  if (!element) return;
  haende.set(element, Infinity);
  griffe.add(element);
}

/** Die Hand lässt los: noch `nachlaufMs` gehalten. */
export function lasse(element, jetzt = uhr(), nachlaufMs = NACHLAUF_MS) {
  if (!element) return;
  haende.set(element, jetzt + nachlaufMs);
  griffe.delete(element);
  nachlaufBis = Math.max(nachlaufBis, jetzt + nachlaufMs);
}

/** Ein kurzer Griff (Rad, Taste, Tippen): gehalten bis `NACHLAUF_MS` danach — es sei denn, die Hand greift ohnehin. */
export function beruehre(element, jetzt = uhr(), nachlaufMs = NACHLAUF_MS) {
  if (!element) return;
  const bis = haende.get(element);
  if (bis === Infinity) return;
  haende.set(element, Math.max(bis ?? 0, jetzt + nachlaufMs));
  nachlaufBis = Math.max(nachlaufBis, jetzt + nachlaufMs);
}

/**
 * Löst jeden Griff (Fenster verliert den Fokus, Seite wird verborgen): Ohne Zeiger-Loslassen bliebe ein Element sonst
 * für immer in `griffe`, und `handIrgendwo` hielte jedes Mischungsecho an.
 */
export function lasseAlle(jetzt = uhr()) {
  for (const el of [...griffe]) lasse(el, jetzt);
}

/**
 * Für Rückschreiber, die viele Regler auf einmal setzen (das Mischungsecho): Sie warten, bis die Hand fertig ist,
 * statt einen Regler unter ihr zurückzusetzen.
 */
export function handIrgendwo(jetzt = uhr()) {
  for (const el of griffe) {
    // Ein Element, das die Seite verlassen hat, hält nichts mehr fest.
    if (el && el.isConnected === false) griffe.delete(el);
  }
  return griffe.size > 0 || jetzt < nachlaufBis;
}

export function istGehalten(element, jetzt = uhr()) {
  if (!element) return false;
  const bis = haende.get(element);
  return bis !== undefined && jetzt < bis;
}

/** Das Regelfeld zu einem Ereignisziel: das Feld selbst oder das Feld in einer Drehknopf-Hülle. */
function reglerVon(ziel) {
  if (!ziel || typeof ziel.closest !== 'function') return null;
  if (ziel.matches?.('input[type=range], input[type=number]')) return ziel;
  const huelle = ziel.closest('.dreh, .gf-knopf');
  return huelle?.querySelector?.('input[type=range]') ?? null;
}

/**
 * Hält die Hand-Marke für jede Eingabeart an jedem Regelfeld unter `wurzel` (einmal je Seite rufen). Gibt die Abmeldung
 * zurück.
 * @param {EventTarget} wurzel
 */
export function ruesteHandWache(wurzel) {
  if (!wurzel?.addEventListener) return () => {};
  const ac = new AbortController();
  const s = { signal: ac.signal, capture: true, passive: true };
  // Je Zeiger sein Regler: Ein zweiter Finger oder Stift überschreibt den ersten nicht, und jeder lässt beim eigenen
  // Loslassen nur seinen Regler los — und den erst, wenn kein anderer Zeiger ihn noch hält.
  const gegriffen = new Map();
  const zeigerVon = (e) => e?.pointerId ?? 0;
  const loslassen = (e) => {
    const id = zeigerVon(e);
    const r = gegriffen.get(id);
    if (!r) return;
    gegriffen.delete(id);
    if (![...gegriffen.values()].includes(r)) lasse(r);
  };
  wurzel.addEventListener('pointerdown', (e) => { const r = e.button === 2 ? null : reglerVon(e.target); if (r) { gegriffen.set(zeigerVon(e), r); greife(r); } }, s);
  wurzel.addEventListener('pointerup', loslassen, s);
  wurzel.addEventListener('pointercancel', loslassen, s);
  wurzel.addEventListener('lostpointercapture', loslassen, s);
  for (const art of ['wheel', 'keydown', 'keyup', 'input']) {
    wurzel.addEventListener(art, (e) => { if (!(e.buttons & 2)) beruehre(reglerVon(e.target)); }, s);
  }
  // Sicherheitsnetz: Ein Fenster ohne Fokus oder eine verborgene Seite hält keinen Regler fest.
  const allesLos = () => { gegriffen.clear(); lasseAlle(); };
  const fenster = typeof window !== 'undefined' ? window : null;
  fenster?.addEventListener?.('blur', allesLos, { signal: ac.signal });
  const dok = wurzel.ownerDocument ?? (typeof document !== 'undefined' ? document : null);
  dok?.addEventListener?.('visibilitychange', () => { if (dok.visibilityState === 'hidden') allesLos(); }, { signal: ac.signal });
  return () => ac.abort();
}

// ── Antworten der Engine ─────────────────────────────────────────────────────────────────────────────────────────

/** id → { zug, art: 'live'|'ende', befehl } */
const offen = new Map();
let beobachtet = false;

function merke(id, eintrag) {
  offen.set(id, eintrag);
  while (offen.size > OFFEN_MAX) offen.delete(offen.keys().next().value);
}

/**
 * Nimmt eine Antwort der Engine an (`ok` oder `error` mit `id`). Gibt `true` zurück, wenn sie einem Zug gehörte —
 * dann braucht sie niemand sonst (kein Verlaufseintrag, kein zweiter Wiederholversuch der Seite).
 * @param {object} ereignis
 */
export function liveZugAntwort(ereignis) {
  if (!ereignis || (ereignis.type !== 'ok' && ereignis.type !== 'error') || !Number.isSafeInteger(ereignis.id)) return false;
  const e = offen.get(ereignis.id);
  if (!e) return false;
  offen.delete(ereignis.id);
  if (ereignis.type === 'error') e.zug._fehler(e, ereignis);
  return true;
}

function beobachten(beobachte) {
  if (beobachtet || typeof beobachte !== 'function') return;
  beobachtet = true;
  beobachte((ereignis) => liveZugAntwort(ereignis));
}

// ── Der Zug ──────────────────────────────────────────────────────────────────────────────────────────────────────

/**
 * Ein Regler, der live hört und einmal behält.
 *
 * @param {{
 *   element?: Element|null,
 *   live: (wert: any, art?: 'live'|'ende') => object|object[]|null,
 *   ende?: (wert: any) => void,
 *   sende: (befehl: object) => boolean|void,
 *   beiFehler?: (satz: string) => void,
 *   planen?: (fn: Function) => any,
 *   warte?: (fn: Function, ms: number) => any,
 *   jetzt?: () => number,
 *   beobachte?: Function|null,
 * }} o `planen`, `warte`, `jetzt` und `beobachte` nur für Prüfungen ohne Browser.
 */
export function liveZug(o) {
  const { element = null, live, ende = () => {}, sende, beiFehler = () => {} } = o;
  const planen = o.planen ?? bildPlanen;
  const warte = o.warte ?? ((fn, ms) => setTimeout(fn, ms));
  const jetzt = o.jetzt ?? uhr;
  beobachten(o.beobachte === undefined ? beobachteEreignisse : o.beobachte);

  let zugOffen = false;
  let geplant = false;       // ein Bild ist bestellt
  let wartend = false;       // ein Wert wartet auf sein Bild
  let wartenderWert;         // der jüngste, noch nicht gesendete Wert
  let letzterGesendet;       // der zuletzt gesendete Live-Wert dieses Zuges
  let hatGesendet = false;
  let nachgeholt = 0;
  let fehlerGemeldet = false;
  let endeGemacht = false;
  let letztesEnde;
  let zerstoert = false;
  let folge = 0;
  let runde = 0;             // zählt Aufrufe von `schicke` (ein Bild, ein Ende); eine Wiederholung ist keine neue Runde
  let letzteBewegung = -Infinity;

  function fehler(satz) {
    if (fehlerGemeldet || !satz) return;
    fehlerGemeldet = true;
    try { beiFehler(satz); } catch { /* Ein Anzeigefehler darf den Zug nicht anhalten. */ }
  }

  /**
   * Schickt einen oder mehrere Befehle; gibt die gesendeten Einträge zurück. `live` erfährt die Art (`live` im Zug,
   * `ende` für den letzten Wert und den Rückweg eines Abbruchs), damit ein Regler die Hand mitschicken kann.
   */
  function schicke(wert, art, versuch = 1) {
    let befehle = live(wert, art);
    if (befehle == null) return [];
    if (!Array.isArray(befehle)) befehle = [befehle];
    runde += 1;
    const gesendet = [];
    for (const roh of befehle) {
      if (!roh) continue;
      const befehl = Number.isSafeInteger(roh.id) ? roh : { ...roh, id: neueId() };
      const eintrag = { zug: api, art, befehl, wert, versuch, folge: ++folge, runde };
      merke(befehl.id, eintrag);
      if (sende(befehl) === false) {
        offen.delete(befehl.id);
        fehler('Nicht gesendet: keine Verbindung zur Engine.');
        continue;
      }
      gesendet.push(eintrag);
    }
    return gesendet;
  }

  function bild() {
    geplant = false;
    if (zerstoert || !wartend) return;
    wartend = false;
    const w = wartenderWert;
    schicke(w, 'live');
    letzterGesendet = w;
    hatGesendet = true;
  }

  function bestelle() {
    if (geplant || zerstoert) return;
    geplant = true;
    planen(bild);
  }

  const api = {
    /** Merkt den Wert (aus `input`/`beiZug`), hält die Hand und bestellt ein Bild; im Bild geht der letzte Wert. */
    wert(w) {
      if (zerstoert) return;
      if (!zugOffen) {
        zugOffen = true;
        fehlerGemeldet = false;
        hatGesendet = false;
        nachgeholt = 0;
        endeGemacht = false;
      }
      if (element) greife(element);
      letzteBewegung = jetzt();
      wartenderWert = w;
      wartend = true;
      bestelle();
    },
    /** Behalten: den letzten Live-Wert, falls noch offen, dann `ende(w)` — genau einmal je Zug. */
    ende(w) {
      if (zerstoert) return;
      if (!zugOffen && endeGemacht && Object.is(w, letztesEnde)) return;
      const war = zugOffen;
      zugOffen = false;
      endeGemacht = true;
      letztesEnde = w;
      if (element) lasse(element, jetzt());
      // Der Wert des Endes geht immer noch einmal als Live-Befehl: Er darf nicht verloren gehen, und ohne Zug davor
      // (Doppelklick, Zahleneingabe) ist er der einzige. Ein offenes Bild ist damit erledigt.
      wartend = false;
      if (war || !hatGesendet || !Object.is(w, letzterGesendet)) {
        schicke(w, 'ende');
        letzterGesendet = w;
      }
      try { ende(w); } catch (e) { fehler(e?.message || 'Der Wert ließ sich nicht behalten.'); }
    },
    /**
     * Abbruch ohne Behalten (Escape, `pointercancel`, Fokusverlust, Loslassen ohne Änderung): Der Wert `w` — der Stand
     * vor dem Zug — geht noch einmal hinaus, falls die Engine einen anderen gehört hat; die Hand lässt los, der Zug
     * schliesst, `ende` wird nicht gerufen (keine Tat, kein Rückgängig-Schritt). Ohne offenen Zug tut es nichts.
     */
    abbrechen(w) {
      if (zerstoert || !zugOffen) return;
      zugOffen = false;
      wartend = false;
      if (element) lasse(element, jetzt());
      if (w !== undefined && hatGesendet && !Object.is(w, letzterGesendet)) {
        // Als „ende“ verschickt: Der Rückweg darf an der Ratenbremse nicht verloren gehen (Wiederholung).
        schicke(w, 'ende');
        letzterGesendet = w;
      }
    },
    /**
     * Schickt den Wert `w` wie den Befehl eines Endes — mit Wiederholung, falls die Ratenbremse ihn verwirft —, ohne
     * `ende` zu rufen und ohne einen Zug zu öffnen.
     */
    endeSenden(w) {
      if (zerstoert) return;
      schicke(w, 'ende');
      letzterGesendet = w;
    },
    /** Läuft gerade ein Zug? Ein Zug ohne Wert seit `ZUG_VERFALL_MS` gilt als beendet (Sicherheitsnetz). */
    get laeuft() {
      if (zugOffen && jetzt() - letzteBewegung >= ZUG_VERFALL_MS) {
        zugOffen = false;
        wartend = false;
        if (element) lasse(element, jetzt());
      }
      return zugOffen;
    },
    /** Keine Sendung mehr; offene Antworten verfallen still. */
    zerstoere() {
      zerstoert = true;
      wartend = false;
      for (const [id, e] of offen) if (e.zug === api) offen.delete(id);
    },
    /** Intern: Antwort `error` auf einen eigenen Befehl. */
    _fehler(eintrag, ereignis) {
      if (zerstoert) return;
      if (ereignis.code === 'ueberlastet') {
        if (eintrag.art === 'ende') {
          if (eintrag.versuch >= ENDE_VERSUCHE) { fehler('Die Engine war überlastet; der Wert kam nicht an.'); return; }
          warte(() => {
            if (zerstoert || eintrag.runde !== runde || zugOffen) return;
            const befehl = { ...eintrag.befehl, id: neueId() };
            merke(befehl.id, { ...eintrag, befehl, versuch: eintrag.versuch + 1, folge: ++folge });
            if (sende(befehl) === false) { offen.delete(befehl.id); fehler('Nicht gesendet: keine Verbindung zur Engine.'); }
          }, ENDE_WIEDERHOLEN_MS);
          return;
        }
        // Live: verworfen.
        if (eintrag.folge === folge && !wartend && zugOffen && nachgeholt < LIVE_NACHHOLEN) {
          nachgeholt += 1;
          wartenderWert = eintrag.wert;
          wartend = true;
          bestelle();
        }
        return;
      }
      fehler(ereignis.message || 'Die Engine hat den Wert abgelehnt.');
    },
  };
  return api;
}
