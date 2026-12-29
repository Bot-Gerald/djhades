import { zeitBeats } from './schnitt-ebenen-modell.js';

/**
 * Welches Muster klingt bei `tick` einer laufenden Kette, und wo darin?
 *
 * Die Engine legt die Kette aus wie `compile_live_state`
 * (`engine/src/projekt/planung/compiler.rs`): Glied für Glied, jedes so oft
 * hintereinander, wie `repeats` sagt (0 überspringt es), und die Schleife läuft
 * über die Summe. Ihre Position zählt auf dieser ganzen Zeitachse; das Studio
 * zeigt aber ein Muster.
 */
export function kettenLage(folge, tick) {
  if (!Array.isArray(folge) || !Number.isFinite(tick) || tick < 0) return null;
  let gesamt = 0;
  for (const g of folge) {
    if (!(g?.laenge > 0) || !Number.isInteger(g.wiederholungen) || g.wiederholungen < 0) return null;
    gesamt += g.laenge * g.wiederholungen;
  }
  if (!(gesamt > 0)) return null;
  let rest = tick % gesamt;
  for (const [glied, g] of folge.entries()) {
    const spanne = g.laenge * g.wiederholungen;
    if (rest < spanne) {
      const wiederholung = Math.floor(rest / g.laenge);
      return { glied, wiederholung, muster: g.muster, tick: rest - wiederholung * g.laenge };
    }
    rest -= spanne;
  }
  return null;
}

/**
 * Wo das erste Glied der Kette beginnt, das `muster` spielt, in Ticks auf derselben Zeitachse wie bei `kettenLage` -
 * das Gegenstück dazu: `kettenLage(folge, kettenVersatz(folge, m) + t)` nennt `m` und `t` für jedes `t` unter der
 * Länge von `m`. Ein Glied mit 0 Wiederholungen klingt nie und zählt nicht. `null`, wenn die Folge ungültig ist
 * (dieselbe Prüfung wie oben) oder das Muster in ihr nie klingt.
 */
export function kettenVersatz(folge, muster) {
  if (!Array.isArray(folge)) return null;
  let gesamt = 0;
  for (const g of folge) {
    if (!(g?.laenge > 0) || !Number.isInteger(g.wiederholungen) || g.wiederholungen < 0) return null;
    gesamt += g.laenge * g.wiederholungen;
  }
  if (!(gesamt > 0)) return null;
  let versatz = 0;
  for (const g of folge) {
    if (g.muster === muster && g.wiederholungen > 0) return versatz;
    versatz += g.laenge * g.wiederholungen;
  }
  return null;
}

/**
 * Die Laufbindung nach einer quittierten Klang-Tat. Eine solche Tat ändert weder Noten noch Musterlänge noch Kette:
 * Spielte die Zeitlinie die Revision davor, gilt sie für die Revision danach weiter. Die Engine plant dafür nicht neu
 * und meldet keine `seqZeitlinie`; die Aufnahme und das Neuladen vergleichen aber die Revision.
 */
export function laufBindungNachKlangTat(bindung, {vorher, nachher} = {}) {
  if (!bindung || !vorher || !nachher || vorher === nachher || bindung.revision !== vorher) return bindung;
  return {...bindung, revision: nachher};
}

/** Was die Engine laut Meldung `seqZeitlinie` an dieser Adresse gebunden hat, für die Auftragslogik des Studios; `null`,
 * wenn sie nichts gebunden hat. */
export function laufBindungAusMeldung(e) {
  return e?.aktiv ? {revision: e.revision, muster: e.muster, quelle: e.quelle, projekt: e.projekt ?? null,
    streamEpoche: e.streamEpoche, zeitlinienEpoche: e.zeitlinienEpoche} : null;
}

/** So lange rollt die Anzeige ohne neuen Messpunkt mit dem zuletzt gemessenen Tempo weiter; danach steht sie. */
export const ROLLEN_HOECHSTENS_MS = 3000;
/** Position der Engine: 960 Ticks je Viertel (`status.seqPositionen`). */
const VIERTEL = 960, TAKT = 4 * VIERTEL;
/** Bis zu einem Viertel Abweichung läuft der Kopf kurz schneller oder langsamer; darüber ist der Ton selbst gesprungen. */
const FANG = VIERTEL, GLEITEN_MS = 120, LANGSAMSTENS = 0.25, SCHNELLSTENS = 4;
/** Zwei Messungen des Tempos sind gleich, wenn sie höchstens so weit auseinanderliegen (ein Plantausch verfälscht eine). */
const TEMPO_GLEICH = 0.02;
const rest = (x, n) => ((x % n) + n) % n;
/** Spielen zwei Pläne ein gemeinsames Muster? Nennt einer keine, spricht nichts dagegen. */
const teiltMuster = (a, b) => !a?.folge?.length || !b?.folge?.length || b.folge.some(g => a.folge.some(h => h.muster === g.muster));

/**
 * Legt eine Stelle, die von der Messung `m` aus weitergezählt ist, in den Kreis: `[tick, Runden seit der Messung]`. Vor dem
 * Kreis läuft der Ton geradeaus in ihn hinein, an seinem Ende beginnt er von vorn; rückwärts (die Ausgabelatenz) kommt er nur
 * aus dem Kreis, wenn er schon einmal herum ist. Hinter dem Kreis steht er nur, bis die Engine auf dem nächsten Schlag
 * springt.
 */
export function rundlauf(t, m) {
  const k = m.kreis, weite = k ? k.bis - k.von : 0;
  if (!(weite > 0) || m.tick >= k.bis || (t < k.bis && (t >= k.von || m.tick < k.von || !k.runde))) return [t, 0];
  const n = Math.floor((t - k.von) / weite);
  return [t - n * weite, n];
}
/** Der Kreis einer Meldung `seqPositionen[]`, sonst `null`. */
export const kreisAus = k => (Number.isSafeInteger(k?.vonTick) && Number.isSafeInteger(k.bisTick) && k.vonTick >= 0 && k.bisTick > k.vonTick
  ? {von: k.vonTick, bis: k.bisTick, runde: Number.isSafeInteger(k.runde) ? k.runde : 0} : null);

/**
 * Der Abspielkopf einer Adresse: Wo im laufenden Plan steht der Ton, den man jetzt hört?
 *
 * `uhr` ist die Berichtsuhr (`hoer-uhr.js`), `versatz()` der Versatz in Millisekunden.
 */
export function erstelleSeqAbspielkopf({uhr, versatz = () => 0}) {
  let abschnitte = [], tempo = null, kandidat = null, gezeigt = null;
  const zeitVon = m => (m.achse ? uhr.zeit(m.strom, m.frame) : null) ?? m.empfangen;
  const letzter = () => abschnitte.at(-1) ?? null;
  /** Die Schleife, in die gefaltet wird. Liegt der Messpunkt hinter ihrem Ende, spielt die Engine noch oder schon eine
   * andere: dann ohne Faltung, bis eine Messung wieder passt. */
  const schleifeVon = a => (a.schleife && a.m.tick < a.schleife ? a.schleife : null);
  /** Die Lage eines Abschnitts `ms` nach seinem Messpunkt, in seine Schleife gelegt; im ersten Umlauf nie vor dem Anfang. */
  function lageIn(a, ms) {
    const roh = a.m.tick + ms * (tempo ?? 0), s = schleifeVon(a);
    if (roh <= 0 && a.erster && a.m.umlauf === 0) return 0;
    const [t] = rundlauf(roh, a.m);
    return s ? rest(t, s) : t < 0 ? rest(t, TAKT) : t;
  }
  /** Einer ohne Messpunkt zählt noch nicht: Sein Vorgänger rollt weiter. */
  function abschnittBei(t) {
    let wahl = null;
    for (const a of abschnitte) if (a.m && (wahl === null || a.ab <= t)) wahl = a;
    return wahl;
  }
  return {
    leeren() { abschnitte = []; gezeigt = null; },
    /**
     * Die Engine meldet, was sie ab jetzt spielt. `schluessel` sind Stream- und Zeitlinien-Epoche, `marke` steht für den
     * Inhalt: Ist beides wie zuvor, ändert sich nichts. Bei gleicher Epoche (nahtloser Tausch) läuft dieselbe Uhr weiter,
     * in die neue Schleife gelegt — so rechnet auch die Engine (`uebernimm_lauf`).
     */
    plan({schluessel, marke = '', inhalt = null, schleife: laenge = null, tempo: hinweis = null}, jetzt) {
      const alt = letzter(), schleife = laenge > 0 ? laenge : null;
      if (hinweis > 0) { if (tempo === null || !alt) tempo = hinweis; kandidat = hinweis; }
      if (alt && alt.schluessel === schluessel && alt.marke === marke && alt.schleife === schleife) { alt.inhalt = inhalt; return; }
      const gleicheUhr = alt?.schluessel === schluessel;
      let m = null;
      if (gleicheUhr && alt.m) {
        const hier = alt.schleife === schleife ? null : lageIn(alt, jetzt - zeitVon(alt.m));
        // `umlauf: -1`: gerechnet, nicht gemessen — kein Partner für das Tempo und kein erster Umlauf.
        m = hier === null ? alt.m : {...alt.m, tick: schleife ? rest(hier, schleife) : hier, umlauf: -1, achse: false, empfangen: jetzt};
      }
      // Ein anderes Muster beginnt mit seiner ersten Runde, wie in der Engine.
      if (m && !teiltMuster(alt.inhalt, inhalt)) m = {...m, durchlauf: 0, kreis: null};
      if (alt && !alt.m) abschnitte.pop();
      const neu = {schluessel, marke, inhalt, schleife, m,
        ab: gleicheUhr && !alt.m ? alt.ab : jetzt, erster: !abschnitte.length};
      abschnitte.push(neu);
      // Nur was der größte Versatz noch erreicht, und der Abschnitt davor.
      while (abschnitte.length > 2 && abschnitte[1].ab < jetzt - 2000) abschnitte.shift();
    },
    /** Ein Messpunkt aus dem Statusbericht. Fremde Epoche, ein schon bekannter oder ein kaputter Punkt ändern nichts:
     * Die Anzeige rollt weiter, sie wird davon nicht dunkel. */
    messen(punkt, jetzt) {
      const a = letzter();
      if (!a || !punkt || !Number.isFinite(jetzt) || `${punkt.streamEpoche}:${punkt.zeitlinienEpoche}` !== a.schluessel) return false;
      let tick;
      try { tick = zeitBeats(punkt.position, 1); } catch { return false; }
      if (!(tick >= 0) || !['geraeteframe', 'umlauf'].every(k => Number.isSafeInteger(punkt[k]) && punkt[k] >= 0)) return false;
      if (a.m && punkt.geraeteframe <= a.m.frame) return false;
      const strom = punkt.streamEpoche, frame = punkt.geraeteframe, jeFrame = uhr.jeFrame(strom);
      // `durchlauf` zählt über einen Plantausch weiter; eine ältere Engine nennt nur den Umlauf.
      const durchlauf = Number.isSafeInteger(punkt.durchlauf) ? punkt.durchlauf : punkt.umlauf;
      const m = {tick, umlauf: punkt.umlauf, durchlauf, strom, frame, achse: jeFrame !== null, empfangen: jetzt, kreis: kreisAus(punkt.kreis)};
      if (a.m && a.m.umlauf === m.umlauf && m.tick > a.m.tick) {
        // Aus zwei Geräteframes ist das Tempo genau; aus zwei Empfangszeiten nur ungefähr, dann gemittelt.
        const genau = m.achse && a.m.achse, ms = genau ? (frame - a.m.frame) * jeFrame : jetzt - a.m.empfangen;
        const k = ms > 0 ? (m.tick - a.m.tick) / ms : 0, gleich = x => x > 0 && Math.abs(k / x - 1) <= TEMPO_GLEICH;
        if (k > 0) {
          if (tempo === null || (genau && (gleich(tempo) || gleich(kandidat)))) tempo = k;
          else if (!genau) tempo += (k - tempo) * 0.2;
          kandidat = k;
        }
      }
      a.m = m;
      return true;
    },
    /** Eine neue Verbindung: Die nächste Messung gilt, auch wenn ihre Frames von vorn zählen (neu gestartete Engine). */
    loslassen() { for (const a of abschnitte) if (a.m) a.m = {...a.m, empfangen: zeitVon(a.m), achse: false, frame: -1, umlauf: -1}; },
    /** Was der jüngste Plan spielt, auch vor seiner ersten Messung. */
    inhalt: () => letzter()?.inhalt ?? null,
    /** Welche Takte die Engine laut letzter Messung kreisen lässt: `{von, bis, runde}` in Ticks des Plans, sonst `null`. */
    kreis: () => letzter()?.m?.kreis ?? null,
    /** Hat die Engine den jüngsten Plan schon gemessen? */
    gemessen: () => (letzter()?.m?.umlauf ?? -1) >= 0,
    /** Der Kreis ist eben ausgeschaltet: Der Kopf läuft an seinem Ende schon jetzt geradeaus weiter. */
    kreisAus() { for (const a of abschnitte) if (a.m) a.m = {...a.m, kreis: null}; },
    /** Was man jetzt hört: `{tick, durchlauf, inhalt}`, `tick` auf der Zeitachse des Plans, `durchlauf` der Schleife ab 0;
     * `null` vor der ersten Messung. */
    lies(jetzt) {
      if (!Number.isFinite(jetzt)) return null;
      const v = versatz(), a = abschnittBei(jetzt - v);
      if (!a) return null;
      const seit = Math.max(0, jetzt - zeitVon(a.m)), s = schleifeVon(a);
      const anfang = a.erster ? Math.min(0, a.ab - zeitVon(a.m)) : -Infinity;
      const ms = Math.max(anfang, Math.min(seit, ROLLEN_HOECHSTENS_MS) - v);
      let tick = lageIn(a, ms);
      const steht = seit > ROLLEN_HOECHSTENS_MS || ms === anfang || (a.erster && tick === 0);
      // Steht er im Kreis, ist der Kreis seine Schleife; wer erst hineinläuft, kommt geradeaus.
      const k = a.m.kreis, weite = k && tick >= k.von && tick < k.bis ? k.bis - k.von : 0;
      // Zwischen zwei Messungen und über einen Plantausch hinweg gleitet der Kopf, statt zu springen, und nie rückwärts.
      if (gezeigt && tempo > 0 && !steht) {
        const weg = Math.max(0, jetzt - gezeigt.zeit) * tempo, runde = !weite ? s : gezeigt.tick >= k.von ? weite : 0;
        let d = tick - (gezeigt.tick + weg);
        if (runde) d = rest(d + runde / 2, runde) - runde / 2;
        if (Math.abs(d) <= FANG) {
          const zug = weg + d * (1 - Math.exp(-weg / tempo / GLEITEN_MS));
          tick = gezeigt.tick + Math.min(weg * SCHNELLSTENS, Math.max(weg * LANGSAMSTENS, zug));
          if (weite) tick = tick >= k.bis ? k.von + rest(tick - k.von, weite) : tick;
          else if (s) tick = rest(tick, s);
        }
      }
      gezeigt = {tick, zeit: jetzt};
      const um = weite || s, roh = a.m.tick + ms * (tempo ?? 0), naht = um ? Math.round((roh + rest(tick - roh + um / 2, um) - um / 2 - tick) / um) : 0;
      return {tick, durchlauf: Math.max(0, a.m.durchlauf + naht), inhalt: a.inhalt};
    },
    /** Schätzt die Lage des laufenden Plans in Ticks, wie die Engine sie rechnet (ohne Versatz). Nur für den Übergang auf
     * einen Nachfolgeplan (`abTakt`), nie fürs Bild; ohne frischen Messpunkt dieses Plans `null`. */
    voraus(jetzt, ticksJeMs) {
      const m = letzter()?.m;
      if (!m || !Number.isFinite(jetzt) || !(ticksJeMs > 0) || jetzt - m.empfangen > 500) return null;
      return rundlauf(m.tick + Math.max(0, jetzt - zeitVon(m)) * ticksJeMs, m)[0];
    },
  };
}
