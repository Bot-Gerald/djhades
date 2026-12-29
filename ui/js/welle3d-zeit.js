// Die Zeit der 3D-Ansicht eines Decks: Kopfuhr, Raster, Sicht, Spanne, Sprungplan, Quittung.
//
// Reine Rechnung ohne DOM und ohne Zeitgeber: Die Seite reicht Statusobjekte und `performance.now()` herein.
import { stelleKurz } from './schnitt-sicht.js';

/** Länger als so viele Millisekunden ohne Bericht steht der Kopf. */
export const HALTE_MS = 350, HART_S = 0.15, TAU_MS = 100, SCHAERFE_MS = 3000, QUITTUNG_MS = 1500;

/** Unterhalb des erwarteten Landepunkts gilt ein Bericht noch als Landung: die Unschärfe der Kopfuhr. */
const LANDE_TOLERANZ_S = 0.05;
/** Beim ruhigen Mitlaufen wandert der Kopf zwischen diesen Anteilen der Spanne. */
const RUHIG_VON = 0.15, RUHIG_BIS = 0.85;
/** So weit trägt ein `beatJump` (Grenze der Engine). */
const SPRUNG_BEATS_MAX = 65536;

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }

/** Der wirksame Pitch in Prozent: die Grenze, wenn das Deck an ihr begrenzt ist, sonst der gewünschte. */
function pitchVon(deck) {
  const p = deck?.pitchGrenze?.begrenzt ? deck.pitchGrenze.maxProzent : deck?.pitchProzent;
  return Number.isFinite(p) ? p : 0;
}

/**
 * Wie schnell die Dateizeit des Decks läuft: 0, wenn es nichts spielt (kein Track, steht, am Ende, wartet auf
 * Material), sonst `1 + p / 100`.
 *
 * @param {object} deck Deckobjekt des Statusberichts
 * @returns {number}
 */
export function wirksameRate(deck) {
  if (!deck?.hatTrack || !deck.laeuft || deck.amEnde || deck.wartetAufQuelle) return 0;
  return Math.max(0, 1 + pitchVon(deck) / 100);
}

function schleifeVon(deck) {
  if (!deck?.loopAn) return null;
  const { loopVonS: von, loopBisS: bis, positionS: pos } = deck;
  if (!(Number.isFinite(von) && Number.isFinite(bis) && bis > von && von <= pos && pos < bis)) return null;
  return { von, bis };
}

function gleicheSchleife(a, b) {
  if (!a || !b) return !a && !b;
  return a.von === b.von && a.bis === b.bis;
}

/**
 * Ein neuer Anker der Kopfuhr aus einem Bericht. Weicht die Vorhersage höchstens 0,15 s ab, wird die Abweichung
 * weich abgebaut (`fehlerS`, Zeitkonstante `tauMs`); `tauMs` ist so gewählt, dass die angezeigte
 * Geschwindigkeit immer zwischen der halben und der anderthalbfachen Rate bleibt — nie rückwärts. Sonst springt
 * der Kopf auf den Bericht (hart): ohne alten Anker, bei Stand, bei einer neuen Schleife, bei neuer Dauer.
 *
 * @param {object|null} alt voriger Anker
 * @param {object} deck Deckobjekt des Statusberichts
 * @param {number} jetztMs Zeit des Eintreffens (`performance.now()`)
 * @returns {{posS: number, ms: number, rate: number, fehlerS: number, tauMs: number,
 * schleife: {von: number, bis: number}|null, dauerS: number}}
 */
export function neuerAnker(alt, deck, jetztMs) {
  const rate = wirksameRate(deck);
  const schleife = schleifeVon(deck);
  const posS = Number.isFinite(deck?.positionS) ? deck.positionS : 0;
  const dauerS = Number.isFinite(deck?.dauerS) ? deck.dauerS : 0;
  let fehler = 0;
  let hart = true;
  if (alt) {
    fehler = kopfBei(alt, jetztMs) - posS;
    if (schleife) {
      // Auf dem Kreis der Schleife gefaltet, in (−L/2, L/2]: Ein Umlauf ist keine Abweichung.
      const l = schleife.bis - schleife.von;
      fehler -= l * Math.ceil(fehler / l - 0.5);
    }
    hart = Math.abs(fehler) > HART_S || rate === 0 || alt.rate === 0
      || !gleicheSchleife(alt.schleife, schleife) || alt.dauerS !== dauerS;
  }
  return {
    posS,
    ms: jetztMs,
    rate,
    fehlerS: hart ? 0 : fehler,
    tauMs: hart ? TAU_MS : Math.max(TAU_MS, (Math.abs(fehler) / (0.5 * rate)) * 1000),
    schleife,
    dauerS,
  };
}

/**
 * Der Kopf zu einer Zeit: `posS + Δ · rate + fehlerS · e^(−Δ / tauMs)` mit `Δ` höchstens 350 ms — danach steht er
 * (Brücke, keine Erfindung). In einer Schleife umläufig, sonst auf [0, Dauer] geklemmt.
 *
 * @param {object} anker
 * @param {number} jetztMs
 * @returns {number} Dateisekunden
 */
export function kopfBei(anker, jetztMs) {
  if (!anker) return 0;
  const d = klemme(jetztMs - anker.ms, 0, HALTE_MS);
  let x = anker.posS + (d / 1000) * anker.rate + anker.fehlerS * Math.exp(-d / anker.tauMs);
  if (anker.schleife) {
    const { von, bis } = anker.schleife;
    const l = bis - von;
    x = von + ((((x - von) % l) + l) % l);
  }
  x = Math.max(0, x);
  return anker.dauerS > 0 ? Math.min(x, anker.dauerS) : x;
}

/**
 * Das Taktraster eines Tracks. `grund` kommt aus `deckRaster(track)` (`deck-tempo.js`, Hand vor Analyse) — dieses
 * Modul bleibt importfrei vom Pult. Takt 1 ist der erste Taktanfang ab 0 s; eine musikalische Eins erkennt die
 * Engine nicht.
 *
 * @param {object|null} grund
 * @param {object} [track] `trackLoaded.track`
 * @returns {{intervalS: number, beatsPerBar: number, ersterTaktS: number, quelle: 'analyse'|'manuell'|'tap',
 * unsicher: boolean, gewissBisS: number}|null}
 */
export function taktRaster(grund, track) {
  if (!grund || !(grund.intervalS > 0) || !Number.isFinite(grund.anchorS)) return null;
  const bpb = Number.isInteger(grund.beatsPerBar) && grund.beatsPerBar >= 1 ? grund.beatsPerBar : 4;
  const eins = Number.isFinite(grund.downbeatIndex) ? Math.trunc(grund.downbeatIndex) : 0;
  const quelle = ['manuell', 'tap', 'projekt'].includes(grund.quelle) ? grund.quelle : 'analyse';
  const taktS = bpb * grund.intervalS;
  const t0 = grund.anchorS + eins * grund.intervalS;
  let ersterTaktS = t0 + Math.ceil(-t0 / taktS) * taktS;
  if (ersterTaktS - taktS >= -1e-9) ersterTaktS -= taktS;
  ersterTaktS = Math.max(0, ersterTaktS);
  const fenster = track?.analyseFensterS;
  return {
    intervalS: grund.intervalS,
    beatsPerBar: bpb,
    ersterTaktS,
    quelle,
    unsicher: quelle === 'analyse' && track?.analyse?.nichtKonstant === true,
    gewissBisS: quelle === 'analyse' && Number.isFinite(fenster) && fenster > 0 ? fenster : Infinity,
  };
}

/** Die Stelle in Takten ab Takt 1 (0-basiert, gebrochen). */
export function taktVon(raster, s) {
  return (s - raster.ersterTaktS) / (raster.beatsPerBar * raster.intervalS);
}

/** Eine Zeit als m:ss,d — „4:01,3“. */
export function zeitText(s) {
  if (!Number.isFinite(s)) return '';
  const zehntel = Math.round(Math.max(0, s) * 10);
  const minuten = Math.floor(zehntel / 600);
  const sekunden = Math.floor((zehntel % 600) / 10);
  return `${minuten}:${String(sekunden).padStart(2, '0')},${zehntel % 10}`;
}

/**
 * Eine Stelle in Worten: „T 97“ auf einem Taktanfang, sonst „97.3“ (Takt.Schlag wie im Lineal der Schnittseite).
 * Ohne Raster und vor Takt 1 die Zeit m:ss,d.
 */
export function taktText(raster, s) {
  if (!raster) return zeitText(s);
  const t = taktVon(raster, s);
  if (!(t > -1e-9)) return zeitText(s);
  const n = Math.round(t);
  if (Math.abs(t - n) * raster.beatsPerBar * 4 < 1e-4) return `T ${n + 1}`;
  return stelleKurz(Math.max(0, t), raster.beatsPerBar);
}

/**
 * Wo eine Stelle im Raster steht, für die Kopfleiste und die Taktuhr: Takt und Schlag ab 1, der Takt in seiner Phrase
 * (1 … `phrase`) und wie weit der Takt schon gelaufen ist (0 … 1).
 *
 * @param {{intervalS: number, beatsPerBar: number, ersterTaktS: number}|null} raster
 * @param {number} s
 * @param {number} [phrase] Takte je Phrase
 * @returns {{takt: number, schlag: number, phraseTakt: number, imTakt: number, text: string}|null}
 */
export function taktUndSchlag(raster, s, phrase = 16) {
  if (!raster || !(raster.intervalS > 0) || !(raster.beatsPerBar >= 1) || !Number.isFinite(s)) return null;
  const t = taktVon(raster, s);
  if (!(t > -1e-9)) return null;
  const n = Math.floor(t + 1e-9);
  const imTakt = Math.min(1, Math.max(0, t - n));
  const schlag = Math.min(raster.beatsPerBar, Math.floor(imTakt * raster.beatsPerBar + 1e-9) + 1);
  return { takt: n + 1, schlag, phraseTakt: (n % phrase) + 1, imTakt, text: `T ${n + 1}.${schlag}` };
}

/** Der nächste Taktanfang (gerundet), nie vor Takt 1. */
export function rasteAufTakt(raster, s) {
  if (!raster) return s;
  const n = Math.max(0, Math.round(taktVon(raster, s)));
  return raster.ersterTaktS + n * raster.beatsPerBar * raster.intervalS;
}

/**
 * Wie weit die Spanne der Sicht reicht: mit Raster 4 bis 64 Takte, höchstens 240 s, Vorgabe 16 Takte;
 * ohne Raster 6 bis 240 s, Vorgabe 30 s — nie mehr als die Trackdauer.
 */
export function spanneGrenzen(raster, dauerS) {
  const dauer = Number.isFinite(dauerS) && dauerS > 0 ? dauerS : 0;
  let minS = 6, maxS = 240, vorgabeS = 30;
  if (raster) {
    const taktS = raster.beatsPerBar * raster.intervalS;
    maxS = Math.min(64 * taktS, 240);
    minS = Math.min(4 * taktS, maxS);
    vorgabeS = 16 * taktS;
  }
  maxS = Math.min(maxS, dauer);
  minS = Math.min(minS, maxS);
  return { minS, maxS, vorgabeS: klemme(vorgabeS, minS, maxS) };
}

/** Die Sicht im Track: Spanne höchstens die Dauer, Anfang in [0, Dauer − Spanne] — keine leere Fläche. */
export function klemmeSicht(sicht, dauerS) {
  const dauer = Number.isFinite(dauerS) && dauerS > 0 ? dauerS : 0;
  const spanneS = klemme(Number.isFinite(sicht?.spanneS) ? sicht.spanneS : 0, 0, dauer);
  const anfangS = klemme(Number.isFinite(sicht?.anfangS) ? sicht.anfangS : 0, 0, Math.max(0, dauer - spanneS));
  return { anfangS, spanneS };
}

/**
 * Um den Anker zoomen; er bleibt an seinem Anteil der Sicht. `faktor` ist ein Zoomfaktor wie der von
 * `zoomFaktorAusRad`: größer 1 heißt hinein, die Spanne wird um ihn enger (2 halbiert sie — Knopf „−“), kleiner 1
 * heraus (0,5 verdoppelt sie — Knopf „+“). Das Rad gibt seinen Faktor unverändert herein.
 */
export function zoomeSpanne(sicht, faktor, ankerS, grenzen, dauerS) {
  if (!(faktor > 0)) return klemmeSicht(sicht, dauerS);
  const spanneS = klemme(sicht.spanneS / faktor, grenzen.minS, grenzen.maxS);
  const anteil = sicht.spanneS > 0 ? (ankerS - sicht.anfangS) / sicht.spanneS : 0.5;
  return klemmeSicht({ anfangS: ankerS - anteil * spanneS, spanneS }, dauerS);
}

/** Die Sicht um `deltaS` verschieben. */
export function blaettern(sicht, deltaS, dauerS) {
  return klemmeSicht({ anfangS: sicht.anfangS + deltaS, spanneS: sicht.spanneS }, dauerS);
}

/**
 * Wie weit ein Radereignis blättert: der größere Ausschlag von `deltaX` und `deltaY`, in Pixeln wie
 * `zoomFaktorAusRad` (Zeile = 100/3 px, Seite = 800 px); 100 px Weg sind ein Achtel der Spanne. Positiv ist später.
 */
export function radAlsSekunden(deltaY, deltaX, deltaMode, spanneS) {
  const y = Number.isFinite(deltaY) ? deltaY : 0;
  const x = Number.isFinite(deltaX) ? deltaX : 0;
  const d = Math.abs(x) > Math.abs(y) ? x : y;
  const px = deltaMode === 1 ? d * (100 / 3) : deltaMode === 2 ? d * 800 : d;
  return (px / 100) * (spanneS / 8);
}

/**
 * Die Sicht beim Mitlaufen: Der Kopf steht beim Vorlauf des Blicks. Läuft eine Schleife, die höchstens 60 % der
 * Spanne lang ist, ankert die Sicht an ihrem Anfang und der Kopf pendelt. `ruhig` (weniger Bewegung) blättert: Die
 * alte Sicht bleibt, solange der Kopf zwischen 15 % und 85 % steht, sonst steht er danach bei 15 %.
 */
export function sichtFuerKopf({ kopfS, spanneS, vorlauf, dauerS, schleife, ruhig, alteSicht }) {
  if (schleife && schleife.bis - schleife.von <= 0.6 * spanneS) {
    return klemmeSicht({ anfangS: schleife.von - vorlauf * spanneS, spanneS }, dauerS);
  }
  if (ruhig) {
    if (alteSicht && Math.abs(alteSicht.spanneS - spanneS) < 1e-9) {
      const lage = (kopfS - alteSicht.anfangS) / spanneS;
      if (lage >= RUHIG_VON && lage <= RUHIG_BIS) return klemmeSicht(alteSicht, dauerS);
    }
    return klemmeSicht({ anfangS: kopfS - RUHIG_VON * spanneS, spanneS }, dauerS);
  }
  return klemmeSicht({ anfangS: kopfS - vorlauf * spanneS, spanneS }, dauerS);
}

/**
 * Was ein Druck auf „Springen“ (oder Enter) bewirken würde. Gesendet wird nichts; der Aufrufer schickt `seek`
 * oder `beatJump` nur bei der Art `seek` bzw. `beatJump`.
 *
 *   | {art: 'schaerfen', text: string} | {art: 'seek', positionS: number, text: string}
 *   | {art: 'beatJump', beats: number, landungS: number, text: string}}
 *
 * @returns {{art: 'gesperrt', grund: string, text: string} | {art: 'schon-da', text: string} | {art:
 * 'schaerfen', text: string} | {art: 'seek', positionS: number, text: string} | {art: 'beatJump', beats:
 * number, landungS: number, text: string}}
 */
export function sprungPlan({ deck, raster, kopfS, zielS, zielFrei, dauerS, verbunden, berichtAlterMs, scharf, generationGleich }) {
  const gesperrt = (grund, text) => ({ art: 'gesperrt', grund, text });
  const buchstabe = typeof deck?.deck === 'string' && deck.deck ? deck.deck.toUpperCase() : null;
  if (zielS === null || zielS === undefined || !Number.isFinite(zielS)) return gesperrt('kein-ziel', 'Erst eine Stelle in der Zeitachse wählen.');
  if (!generationGleich) return gesperrt('track-gewechselt', 'Der Track hat gewechselt.');
  if (!verbunden) return gesperrt('getrennt', 'Keine Verbindung zur Engine.');
  if (!deck?.hatTrack) return gesperrt('kein-track', buchstabe ? `Kein Track auf Deck ${buchstabe}.` : 'Kein Track auf diesem Deck.');
  if (!(berichtAlterMs <= HALTE_MS)) return gesperrt('veraltet', 'Der letzte Bericht der Engine ist zu alt.');
  if (deck.loopAn) return gesperrt('schleife', 'Erst die Schleife lösen.');
  if (deck.wartetAufQuelle) return gesperrt('wartet', 'Das Deck lädt gerade an einer Stelle.');
  const schonDa = { art: 'schon-da', text: 'Das Deck ist schon dort.' };
  if (Math.abs(zielS - kopfS) < (raster ? raster.intervalS : 0.25)) return schonDa;
  const stelle = raster ? taktText(raster, zielS) : zeitText(zielS);
  if (!deck.laeuft) return { art: 'seek', positionS: zielS, text: `Springen zu ${stelle} · Deck steht` };
  if (!scharf) return { art: 'schaerfen', text: 'Noch einmal: springt im Lauf' };
  if (raster && !raster.unsicher && !zielFrei) {
    const n = Math.round(taktVon(raster, zielS)) - Math.floor(taktVon(raster, kopfS));
    const beats = n * raster.beatsPerBar;
    if (beats === 0) return schonDa;
    const landungS = kopfS + beats * raster.intervalS;
    // Landet der Sprung hinter dem Trackende, hielte die Engine am Ende an: dann lieber frei an das Ziel.
    const traegt = Math.abs(beats) <= SPRUNG_BEATS_MAX && !(Number.isFinite(dauerS) && dauerS > 0 && landungS > dauerS);
    if (traegt) return { art: 'beatJump', beats, landungS, text: `Springen zu ${stelle} · im Takt` };
  }
  return { art: 'seek', positionS: zielS, text: `Springen zu ${stelle} · frei — nicht im Takt` };
}

/**
 * Was ein Druck auf Enter oder den Knopf „Springen“ tut — der Riegel vor dem Sprungplan.
 *
 * - Eine Tastenwiederholung (gehaltenes Enter, `KeyboardEvent.repeat`) tut nie etwas: Sie schärft nicht und springt
 *   nicht.
 * - Solange ein gesendeter Sprung auf seine Quittung wartet (höchstens `QUITTUNG_MS`), tut auch ein neuer Druck nichts:
 *   Bis der nächste Bericht (10 Hz) die Landung zeigt, rechnet die Kopfuhr noch von der alten Stelle, und ein zweiter
 *   `beatJump` addierte sich in der Engine zum ersten — das Deck landete zwei Sprungweiten weit, bis ans Trackende.
 *
 * @param {{wiederholung: boolean, sprung: {stand: string, gesendetMs: number}|null, jetztMs: number,
 * plan: ReturnType<typeof sprungPlan>}} lage
 * @returns {{tat: 'nichts', grund: 'wiederholung'|'springt'} | {tat: 'hinweis', grund: string, text: string}
 */
export function druckTat({ wiederholung, sprung, jetztMs, plan }) {
  if (wiederholung) return { tat: 'nichts', grund: 'wiederholung' };
  if (sprung?.stand === 'springt' && jetztMs - sprung.gesendetMs < QUITTUNG_MS) return { tat: 'nichts', grund: 'springt' };
  if (plan.art === 'gesperrt') return { tat: 'hinweis', grund: plan.grund, text: plan.text };
  if (plan.art === 'schon-da') return { tat: 'hinweis', grund: 'schon-da', text: plan.text };
  if (plan.art === 'schaerfen') return { tat: 'schaerfen' };
  return { tat: 'senden' };
}

function gesprungenText(imTakt, wartezeitMs) {
  if (wartezeitMs === null) return 'Gesprungen';
  if (wartezeitMs <= 2) return imTakt ? 'Gesprungen · im Takt' : 'Gesprungen';
  const ms = Math.round(wartezeitMs);
  return imTakt
    ? `Gesprungen · ${ms} ms später als im Takt (die Stelle musste erst geladen werden)`
    : `Gesprungen · ${ms} ms später (die Stelle musste erst geladen werden)`;
}

/**
 * Hat der Sprung gewirkt? Solange das Deck auf Material wartet, meldet es das Ziel schon, spielt aber noch die
 * alte Stelle: Das zählt noch nicht. Ist `bereitAnzahl` um genau eins gestiegen, wird die Wartezeit genannt.
 *
 * @returns {{stand: 'wartet'|'gesprungen'|'unbestaetigt', wartezeitMs: number|null, text: string}}
 */
export function quittung({ plan, gesendetMs, jetztMs, deck, bereitAnzahlVorher }) {
  const alter = jetztMs - gesendetMs;
  const imTakt = plan?.art === 'beatJump';
  const erwartet = imTakt ? plan.landungS : plan?.positionS;
  const unbestaetigt = { stand: 'unbestaetigt', wartezeitMs: null, text: 'Keine Bestätigung' };
  if (!Number.isFinite(erwartet)) return unbestaetigt;
  const rate = deck?.laeuft ? Math.max(0, 1 + pitchVon(deck) / 100) : 0;
  const pos = deck?.positionS;
  const gelandet = !deck?.wartetAufQuelle && Number.isFinite(pos)
    && pos >= erwartet - LANDE_TOLERANZ_S
    && pos <= erwartet + (Math.max(0, alter) / 1000) * rate + 0.05;
  if (gelandet && alter <= QUITTUNG_MS) {
    const zuwachs = (Number(deck?.bereitAnzahl) || 0) - (Number(bereitAnzahlVorher) || 0);
    const wartezeitMs = zuwachs === 1 && Number.isFinite(deck?.bereitNachMs) ? deck.bereitNachMs : null;
    return { stand: 'gesprungen', wartezeitMs, text: gesprungenText(imTakt, wartezeitMs) };
  }
  if (alter < QUITTUNG_MS) return { stand: 'wartet', wartezeitMs: null, text: 'Springt …' };
  return unbestaetigt;
}
