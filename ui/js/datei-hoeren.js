// In eine Datei hineinhören, gleich in welcher Liste sie steht: Datei an, Datei aus, still beim Schließen.
//
// Die Engine rechnet die Datei als Dateivorschau, und die übernimmt für ihre Dauer den ganzen Ausgang.
import { dateivorschauSteuerung } from './dateivorschau-stand.js';
import { dateivorschauStop, neueId, schnittVorhoeren } from './protocol.js';
import { symbol } from './symbole.js';
import { beobachteEreignisse, sendeBefehl } from './websocket.js';

/** So lange klingt eine Datei höchstens; das reicht zum Erkennen und hält die Rechnung kurz. */
export const HOER_S = 30;
/** Bei 120 BPM dauert ein Takt zwei Sekunden. */
const BPM = 120, TAKT_S = 2;

/** Ab hier klingt ein ganzer Titel: ab einem Drittel, wo er schon läuft; ein kurzer rückt so weit vor, dass er ausklingt. */
export const hoerStelle = (dauerS) => Math.max(0, Math.min(dauerS / 3, dauerS - HOER_S)) || 0;

/** Ob Studio, Sequenzer, Schnitt oder ein Deck gerade spielt, oder die Summe aufgenommen wird: Die Hörprobe käme mit auf die Aufnahme. */
export const spieltEtwas = (s) => !!s?.audio?.aufnahmeLaeuft || !!s?.sequenzer?.laeuft || !!s?.schnitt?.laeuft || !!s?.seqPositionen?.length || Object.values(s?.decks ?? {}).some((d) => d?.laeuft);

/**
 * @param {{ geaendert?: () => void, studio?: boolean }} w `geaendert` meldet jeden Wechsel von `klingt` und `frei`, nicht jeden
 *   Statusbericht; `studio`: eine Liste im Studio, dort klingt die Datei so leise wie das Stück
 */
export function ruesteDateiHoeren({ geaendert = () => {}, studio = false, sende = sendeBefehl, beobachte = beobachteEreignisse } = {}) {
  let wunsch = null, spielt = null, belegt = false, satz = '', gemeldet = '';
  const steuerung = dateivorschauSteuerung({ neueId, sende, stopBefehl: dateivorschauStop, geaendert: () => weiter() });

  const melde = () => {
    const jetzt = JSON.stringify([wunsch?.pfad, spielt, belegt, satz]);
    if (jetzt === gemeldet) return;
    gemeldet = jetzt;
    geaendert();
  };

  function weiter() {
    const b = steuerung.bild();
    if (spielt && !b.beschäftigt && !['angenommen', 'spielt'].includes(b.phase)) {
      if (b.phase === 'fehler') satz = b.text;
      // Am Ende der Datei gehört der Ausgang wieder dem Stück.
      const zuEnde = b.phase === 'fertig' && !b.stopOffen;
      spielt = null;
      if (zuEnde && !wunsch) { steuerung.stoppen(); return; }
    }
    if (wunsch && !b.beschäftigt && !b.stopOffen) {
      const w = wunsch;
      wunsch = null;
      spielt = w.pfad;
      const r = steuerung.starten((id) => schnittVorhoeren(id, w.name, BPM, [{
        pfad: w.pfad, startTakt: 0, laengeTakte: w.dauerS / TAKT_S, quelleStartS: w.vonS, gain: 1, spur: 0, tonhoeheHalbtoene: 0, tonhoeheModus: 'geschwindigkeit',
      }], [], 0, { studio }), w.name);
      if (r.grund) { spielt = null; satz = r.grund; }
    }
    melde();
  }

  function halt() {
    // Auch was die Steuerung noch spielen sieht: Ein später Statusbericht der vorigen Datei löscht `spielt` zu früh.
    const lief = spielt !== null || ['angenommen', 'spielt'].includes(steuerung.bild().phase);
    wunsch = null;
    spielt = null;
    satz = '';
    if (lief && !steuerung.bild().stopOffen) steuerung.stoppen();
    melde();
  }

  const abmelden = beobachte((e) => {
    if (e?.type === 'hello') { wunsch = null; spielt = null; steuerung.getrennt(); return false; }
    if (e?.type === 'status') {
      belegt = spieltEtwas(e);
      if (belegt && (wunsch || spielt)) halt();
    }
    const meins = steuerung.empfange(e);
    if (e?.type === 'status') melde();
    return meins;
  });

  return {
    /** Diese Datei an; klingt sie schon, geht sie aus. `dauerS` ist die Länge der Datei, `vonS` die Stelle, ab der sie klingt. */
    hoere(pfad, { name = 'Hörprobe', dauerS = HOER_S, vonS = 0 } = {}) {
      if (wunsch?.pfad === pfad || spielt === pfad) { halt(); return; }
      if (belegt) return;
      const rest = Number(dauerS) - vonS;
      satz = '';
      wunsch = { pfad, name, vonS, dauerS: Math.min(HOER_S, rest > 0 ? rest : HOER_S) };
      weiter();
    },
    halt,
    klingt: (pfad) => wunsch?.pfad === pfad || spielt === pfad,
    /** Die Datei, die klingt oder gleich klingt, sonst `null`. */
    pfad: () => wunsch?.pfad ?? spielt,
    /** Falsch, solange sonst etwas spielt. */
    frei: () => !belegt,
    satz: () => satz,
    weg() { halt(); abmelden(); },
  };
}

/**
 * Der Knopf dazu für eine Zeile: Dreieck, solange die Datei schweigt, Quadrat, solange sie klingt. `zeige()` zieht den Stand nach.
 * @param {ReturnType<typeof ruesteDateiHoeren>} hoeren
 * @param {{ pfad: string, name: string, dauerS?: number, vonS?: number }} datei
 */
export function hoerKnopf(hoeren, datei, klasse) {
  const k = document.createElement('button');
  k.type = 'button';
  k.className = klasse;
  let an = null;
  const zeige = () => {
    const jetzt = hoeren.klingt(datei.pfad), frei = hoeren.frei();
    k.disabled = !frei;
    k.title = !frei ? 'Reinhören geht, wenn sonst nichts läuft' : jetzt ? 'Anhalten' : 'Reinhören';
    if (jetzt === an) return;
    an = jetzt;
    k.setAttribute('aria-label', `${datei.name} ${jetzt ? 'anhalten' : 'reinhören'}`);
    k.setAttribute('aria-pressed', String(jetzt));
    k.replaceChildren(symbol(jetzt ? 'halt' : 'spiel', 12));
  };
  k.addEventListener('click', () => hoeren.hoere(datei.pfad, datei));
  zeige();
  return { knopf: k, zeige };
}
