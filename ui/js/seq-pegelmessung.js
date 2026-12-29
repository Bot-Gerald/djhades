/**
 * Die gemessenen Pegel eines Sequenzers: eine Frage für alle Zuschauer, gezeigt zur gehörten Zeit.
 *
 * Rack, Mixer und Summenpegel lesen hier dieselben Zahlen. Die Engine misst nur, solange jemand fragt; fragen drei im selben
 * Bild, geht trotzdem nur eine Frage hinaus.
 */
import { hoerVersatz } from './abgriff.js';
import { pegelFrage } from './seq-mixer-modell.js';
import { beobachteEreignisse, sendeBefehl } from './websocket.js';

/** Abstand der Fragen: jedes zweite Bild bei 60 Hz. Bleibt eine Antwort aus, erst nach der Geduld wieder. */
const ABSTAND_MS = 30, GEDULD_MS = 400;
/** Älter als das ist eine Antwort kein „jetzt“ mehr. */
const ALT_MS = 700;
/** Ab hier klingt die Summe (rund −58 dBFS). */
const TON_AB = 0.0012;
const WEGE = Object.freeze(['raum', 'delay', 'glanz', 'summe', 'duck', 'weich']), LEER = Object.freeze([]);

/** Der Stand ohne Messung. `master` ist `null`, solange die Engine ihn nicht nennt. */
export const PEGEL_STILL = Object.freeze({stimmen: LEER, raum: 0, delay: 0, glanz: 0, summe: 0, duck: 0, weich: 0, master: null, gekuerzt: LEER});

const liste = x => Array.isArray(x) ? x : LEER;
const alsStand = e => {
  const s = {stimmen: liste(e.stimmen), gekuerzt: liste(e.gekuerzt), master: Number.isFinite(e.master) ? e.master : null};
  for (const w of WEGE) s[w] = Number(e[w]) || 0;
  return s;
};

/**
 * @param {{sende: (befehl: object) => unknown, beobachte?: Function, versatz?: () => number, uhr?: () => number}} o
 */
export function erstellePegelmessung({sende, beobachte = beobachteEreignisse, versatz = hoerVersatz, uhr = () => performance.now()}) {
  const leitungen = new Map(), wecker = new Set(), kuerzungen = new Set();
  const leitung = adresse => {
    let l = leitungen.get(adresse);
    if (!l) { l = {gefragt: -Infinity, offen: false, kommt: [], stand: PEGEL_STILL, seit: 0}; leitungen.set(adresse, l); }
    return l;
  };
  const wecke = () => { for (const fn of [...wecker]) fn(); };
  // Lief die Engine ohne Ausgabe an, sagt sie auf jede „keinAudio“, und das Pult öffnete dazu jedes Mal die Gerätewahl.
  const fragen = new Set();
  let ohneTon = false, tonAb = TON_AB;
  const frage = adresse => {
    const befehl = pegelFrage(adresse);
    fragen.add(befehl.id);
    if (fragen.size > 32) fragen.delete(fragen.values().next().value);
    sende(befehl);
  };
  const ab = beobachte(e => {
    // Der Master liegt hinter dem Hörpegel: Leise gehört wecken dieselben Töne, sonst stünden bei −60 dB alle Pegel still.
    if (Number.isFinite(e?.mischung?.seqGainDb)) tonAb = TON_AB * 10 ** (Math.min(0, e.mischung.seqGainDb) / 20);
    if (e?.type === 'status') {
      // Ein Bericht heißt: Es gibt eine Ausgabe. Nur während des Neuaufbaus steht sie.
      ohneTon = !!e.audio?.neuaufbau?.laeuft;
      if (!ohneTon && e.master?.spitze > tonAb) wecke();
      return false;
    }
    if (e?.type === 'error') {
      if (!fragen.delete(e.id) || e.code !== 'keinAudio') return false;
      ohneTon = true;
      return true;
    }
    if (e?.type !== 'seqPegel') return false;
    // Behandelt ist jede, auch eine späte für niemanden: Sonst stünde sie als unbekanntes Ereignis rot im Verlauf des Pults
    // und ließe es neu zeichnen, zwanzigmal je Sekunde.
    fragen.delete(e.id);
    const l = leitungen.get(e.seqDeck ?? 'global');
    if (!l) return true;
    l.offen = false; l.kommt.push({ab: uhr() + versatz(), stand: alsStand(e)});
    if (e.summe > TON_AB || e.raum > TON_AB || e.delay > TON_AB || e.glanz > TON_AB) wecke();
    return true;
  });
  const beitritt = (satz, fn) => { satz.add(fn); return () => satz.delete(fn); };
  return {
    /** Je Bild und Zuschauer: fragt, wenn es Zeit ist, und gibt den Stand, der in diesem Augenblick zu hören ist. */
    lies(adresse = 'global', jetzt = uhr()) {
      const l = leitung(adresse);
      if (ohneTon) { l.offen = false; l.kommt.length = 0; return l.stand = PEGEL_STILL; }
      if (jetzt - l.gefragt >= (l.offen ? GEDULD_MS : ABSTAND_MS)) { l.offen = true; l.gefragt = jetzt; frage(adresse); }
      while (l.kommt.length && l.kommt[0].ab <= jetzt) {
        const k = l.kommt.shift();
        l.stand = k.stand; l.seit = k.ab;
        // Gekürzte Spuren nennt die Engine genau einmal: Es zählt auch eine Antwort, die im selben Bild überholt wird.
        if (k.stand.gekuerzt.length) for (const fn of [...kuerzungen]) fn(adresse, k.stand.gekuerzt);
      }
      if (l.stand !== PEGEL_STILL && jetzt - l.seit > ALT_MS) l.stand = PEGEL_STILL;
      return l.stand;
    },
    /** Ruft `fn`, solange etwas klingt, mehrmals je Sekunde. Gibt das Abmelden zurück. */
    beiTon: fn => beitritt(wecker, fn),
    /** Ruft `fn(adresse, spuren)`, wenn die Engine hörbare Töne unter Last abgegeben hat; `spuren` ab 0 in Rackreihenfolge. */
    beiKuerzung: fn => beitritt(kuerzungen, fn),
    weg() { ab?.(); leitungen.clear(); wecker.clear(); kuerzungen.clear(); },
  };
}

let seite = null;
/** Die eine Messung dieser Seite, über ihren gemeinsamen Sendeweg. */
export const pegelmessung = () => (seite ??= erstellePegelmessung({sende: sendeBefehl}));
