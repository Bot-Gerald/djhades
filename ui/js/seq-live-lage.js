// Die Live-Anzeige des Sequenzers: Eine Stelle entscheidet, was Laufband, Köpfe, Musterknopf und Kettenleiste zeigen.
//
// Die Regel: Solange die Engine an dieser Adresse spielt, steht immer eine Live-Anzeige.
import { ROLLEN_HOECHSTENS_MS, erstelleSeqAbspielkopf, kettenLage } from './seq-abspielkopf.js';
import { berichtsframe, erstelleBerichtsuhr, erstelleHoerVersatz } from './hoer-uhr.js';

const VIERTEL = 960, TAKT = 4 * VIERTEL;
const DUNKEL = Object.freeze({spielt: false, hier: false, band: null, kopf: null, klingt: null, klingtTick: null, kette: null, wartet: null});

/**
 * Die wievielte Runde (ab 0) das Muster an dieser Stelle der Folge spielt, gezählt wie in der Engine: Jedes Vorkommen
 * ist eine Runde, auch mehrere in einem Durchlauf. `null`, wenn es dort nicht klingt.
 */
export function rundeVon(folge, tick, durchlauf) {
  const lage = kettenLage(folge, tick);
  if (!lage || !Number.isSafeInteger(durchlauf)) return null;
  const mal = bis => folge.reduce((n, g, nr) => n + (nr < bis && g.muster === lage.muster ? g.wiederholungen : 0), 0);
  return durchlauf * mal(folge.length) + mal(lage.glied) + lage.wiederholung;
}

/**
 * @param {{spielt: boolean, projekt?: string|null, offen?: string|null, klang?: {muster?: string|null,
 * arrangement?: boolean, folge?: {muster: string, laenge: number, wiederholungen: number}[]}|null, tick?: number|null,
 * durchlauf?: number|null, gezeigt?: {muster: string, ppq: number, laenge: number}|null, rasterSchritt?: number|null}} stand
 * `spielt`: Die Engine spielt an der gewählten Adresse eine Zeitlinie. `projekt` und `offen`: das klingende und das
 * geöffnete Projekt. `klang`: was der laufende Plan spielt — ein Muster oder eine Kette samt Längen, nicht was das
 * Dokument inzwischen sagt. `tick`: die gehörte Lage auf der Zeitachse des Plans, `null` vor der ersten Messung.
 * `gezeigt`: das Muster in Rack und Piano Roll (`laenge` in Ticks). `rasterSchritt`: Schritt eines Beats des alten Rasters.
 * @returns {{spielt: boolean, hier: boolean, band: number|null, kopf: number|null, klingt: string|null, klingtTick: number|null, runde?:
 *   number|null, klingtRunde?: number|null, kette: {glied?: number, anteil?: number, streifen: number}|null}} `band`: Schritt für das
 *   Laufband, im Lauf immer eine Zahl. `kopf`: Schritt im gezeigten Muster oder `null`, wenn ein anderes klingt; `runde` dazu: die wievielte
 *   (`rundeVon`). `klingt`/`klingtTick`: Muster dieses Projekts und Stelle darin, `klingtRunde`: seine wievielte Runde, auch wenn ein anderes
 *   offen ist, `klingtKreis`: die Takte, in denen der Kopf dort gerade kreist, `{von, bis}` in Ticks. `kette`: das laufende Glied, dazu der
 *   Streifen als Rückfall, wenn die Leiste dieses Glied nicht (mehr) zeigt.
 */
export function liveLage({spielt, projekt = null, offen = null, klang = null, tick = null, durchlauf = null, gezeigt = null,
  rasterSchritt = null, wartend = null}) {
  if (!spielt) {
    return rasterSchritt === null || !Number.isFinite(rasterSchritt) ? DUNKEL
      : {...DUNKEL, band: rasterSchritt, kette: {streifen: (Math.floor(rasterSchritt) % 16 + 1) / 16}};
  }
  const bekannt = Number.isFinite(tick) && tick >= 0, t = bekannt ? tick : 0;
  // Nennt die Engine kein Projekt, spricht nichts gegen das geöffnete.
  const hier = offen !== null && (projekt === null || projekt === offen);
  const folge = klang?.folge ?? [], glied = klang?.muster != null || klang?.arrangement ? null : kettenLage(folge, t);
  const muster = klang?.muster ?? glied?.muster ?? null, stelle = glied?.tick ?? t;
  const laenge = glied ? folge[glied.glied].laenge : klang?.muster != null ? folge[0]?.laenge : 0;
  const kopf = hier && bekannt && muster !== null && gezeigt?.muster === muster
    ? (gezeigt.laenge > 0 ? stelle % gezeigt.laenge : stelle) * 4 / gezeigt.ppq : null;
  const streifen = laenge > 0 ? Math.min(1, stelle / laenge) : t % TAKT / TAKT;
  return {spielt: true, hier, band: kopf ?? stelle * 4 / VIERTEL, kopf, runde: kopf === null ? null : rundeVon(folge, t, durchlauf),
    klingt: hier ? muster : null, klingtTick: hier && bekannt && muster !== null ? stelle : null,
    klingtRunde: hier && bekannt && muster !== null ? rundeVon(folge, t, durchlauf) : null,
    kette: hier && glied ? {glied: glied.glied,
      anteil: (glied.wiederholung * laenge + glied.tick) / (laenge * folge[glied.glied].wiederholungen), streifen} : {streifen},
    wartet: hier ? wartend : null};
}

const nummer = adresse => (adresse === 'global' ? 255 : adresse.charCodeAt(0) - 97);
const schleifeAus = folge => {
  const s = folge.reduce((summe, g) => summe + (g.laenge > 0 ? g.laenge * g.wiederholungen : NaN), 0);
  return s > 0 ? s : null;
};
/** So viele Dokumentstände merkt sich eine Adresse: Der Plan hinkt dem Dokument um einige Griffe nach. */
const DOKUMENTE = 8;

/** Der Live-Stand aller Adressen, aus dem gespeist, was die Engine meldet. Ein Wechsel der Adresse findet ihn fertig vor. */
export function erstelleLiveAnzeige() {
  const uhr = erstelleBerichtsuhr(), versatz = erstelleHoerVersatz(), staende = new Map();
  let wegSeit = null, ohneTon = null;
  function standVon(adresse) {
    if (!staende.has(adresse)) {
      staende.set(adresse, {spielend: false, bestaetigt: true, projekt: null, meldung: null, dokumente: [], art: null, folge: [], tick: null,
        kopf: erstelleSeqAbspielkopf({uhr, versatz: versatz.ms})});
    }
    return staende.get(adresse);
  }
  /** Reicht dem Kopf, was der laufende Plan spielt. Seine Folge steht im Dokument derselben Revision; ist es nicht bekannt
   * (ein fremder Schreiber, die Quittung unterwegs), gilt die bisherige Folge weiter, und erst wenn es keine gibt, die des
   * jüngsten Stands. Falsch kann sie dann kurz sein, dunkel wird davon nichts. */
  function planen(st, jetzt) {
    const m = st.meldung;
    if (!m) return;
    const eigene = st.dokumente.filter(d => d.projekt === m.projekt || m.projekt === null);
    const genau = eigene.find(d => d.revision === m.revision), dok = genau ?? eigene.at(-1);
    const arrangement = /Arrangement$/.test(m.quelle), muster = arrangement ? null : m.muster;
    const art = `${m.projekt}|${muster}|${arrangement}`;
    if (genau || art !== st.art || !st.folge.length) {
      st.art = art;
      st.folge = arrangement || !dok ? []
        : muster !== null ? [{muster, wiederholungen: 1, laenge: dok.laengen.get(muster) ?? 0}] : dok.kette;
    }
    // Eine Folge spielt in einem Tempo, dem ihres ersten Musters.
    const bpm = dok?.tempi?.get(st.folge[0]?.muster) ?? dok?.bpm;
    st.kopf.plan({schluessel: m.schluessel, marke: `${art}|${JSON.stringify(st.folge)}`,
      inhalt: {muster, arrangement, folge: st.folge}, schleife: schleifeAus(st.folge),
      tempo: bpm > 0 ? bpm * VIERTEL / 60000 : null}, jetzt);
  }
  function anhalten(st) { Object.assign(st, {spielend: false, bestaetigt: true, meldung: null, art: null, folge: [], wartend: null, tick: null}); st.kopf.leeren(); }
  /** Reißt die Leitung, gilt der letzte Stand noch so lange, wie die Anzeige rollt; danach weiß niemand, ob es klingt. */
  const spielt = (adresse, jetzt) => !!staende.get(adresse)?.spielend && (wegSeit === null || jetzt - wegSeit <= ROLLEN_HOECHSTENS_MS);
  return {
    spielt,
    /** Eine gültige Meldung `seqZeitlinie` (der Aufrufer prüft die `transportRevision`). */
    meldung(adresse, e, jetzt) {
      const st = standVon(adresse);
      if (!e.spielend) { anhalten(st); return; }
      Object.assign(st, {spielend: true, bestaetigt: true, projekt: e.projekt ?? null, wartend: e.wartend ?? null});
      st.meldung = {projekt: st.projekt, revision: e.revision ?? null, muster: e.muster ?? null, quelle: String(e.quelle ?? ''),
        schluessel: `${e.streamEpoche}:${e.zeitlinienEpoche}`};
      planen(st, jetzt);
    },
    /** Ein neuer Dokumentstand dieser Adresse: `{projekt, revision, bpm, tempi: Map(muster → BPM), laengen: Map(muster → Ticks),
     * kette: [{muster, laenge, wiederholungen}]}`. */
    dokument(adresse, dok, jetzt) {
      const st = standVon(adresse);
      st.dokumente = [...st.dokumente.filter(d => d.projekt === dok.projekt && d.revision !== dok.revision), dok].slice(-DOKUMENTE);
      planen(st, jetzt);
    },
    /**
     * Ein Statusbericht. Nach dem Neuverbinden nennt die Engine vor ihrem ersten Bericht jede Zeitlinie, die sie kennt
     * (`server/ws.rs`, `bediene`).
     */
    bericht(status, jetzt) {
      versatz.melde(status.audio?.ausgabelatenzMs, status.audio?.vorratMs);
      const f = berichtsframe(status);
      if (f) uhr.bericht(f.strom, f.frame, f.rate, jetzt);
      // Ohne Ausgabegerät klingt nichts.
      ohneTon = status.audio?.neuaufbau?.laeuft ? ohneTon ?? jetzt : null;
      for (const [adresse, st] of staende) {
        if (!st.bestaetigt) anhalten(st);
        else if (st.spielend) st.kopf.messen(status.seqPositionen?.find(p => p.adresse === nummer(adresse)), jetzt);
      }
    },
    /** Wann zu hören ist, was dieser Messpunkt nennt: nach derselben Uhr, nach der auch der Kopf läuft. */
    hoerzeit: (punkt, empfangen) => (uhr.zeit(punkt?.streamEpoche, punkt?.geraeteframe) ?? empfangen) + versatz.ms(),
    /** So viele Millisekunden liegt das Gehörte hinter dem, was die Engine rechnet. */
    versatzMs: () => versatz.ms(),
    /** Steht die Leitung zur Engine? Gemeldet mit jedem vollen Bild; es zählt der Augenblick des Abrisses. */
    leitung(steht, jetzt) { wegSeit = steht ? null : wegSeit ?? jetzt; },
    /** `hello`: Die letzte Lage bleibt stehen und rollt weiter, bis die Engine sagt, was gilt. */
    neuVerbunden(jetzt) {
      for (const [adresse, st] of staende) {
        if (!spielt(adresse, jetzt)) anhalten(st);
        else { st.bestaetigt = false; st.kopf.loslassen(); }
      }
      uhr.leeren(); wegSeit = null;
    },
    /** Spielt laut letzter bestätigter Meldung an dieser Adresse eine Zeitlinie, und welches Projekt? */
    stand(adresse) {
      const st = staende.get(adresse);
      return st?.spielend && st.bestaetigt ? {spielend: true, projekt: st.projekt} : {spielend: false, projekt: null};
    },
    /** Die Lage, wie die Engine sie rechnet, für einen Plantausch (`seq-abspielkopf.js`, `voraus`). */
    voraus: (adresse, jetzt, ticksJeMs) => staende.get(adresse)?.kopf.voraus(jetzt, ticksJeMs) ?? null,
    /**
     * Für den Kreis: was der laufende Plan spielt, die zuletzt gezeigte Stelle darin und die Takte, die laut Engine
     * kreisen, alles in Ticks des Plans. `null`, wenn hier nichts spielt.
     */
    lauf(adresse) {
      const st = staende.get(adresse);
      return st?.spielend ? {schluessel: st.meldung.schluessel, projekt: st.projekt, folge: st.folge, tick: st.tick, kreis: st.kopf.kreis(),
        gemessen: st.kopf.gemessen()} : null;
    },
    kreisAus: adresse => { staende.get(adresse)?.kopf.kreisAus(); },
    lage({adresse, offen = null, gezeigt = null, rasterSchritt = null}, jetzt) {
      const an = spielt(adresse, jetzt), st = staende.get(adresse), l = an ? st.kopf.lies(ohneTon === null ? jetzt : Math.min(jetzt, ohneTon)) : null;
      if (st) st.tick = l?.tick ?? null;
      const wo = liveLage({spielt: an, projekt: st?.projekt ?? null, offen, klang: l?.inhalt ?? (an ? st.kopf.inhalt() : null),
        tick: l?.tick ?? null, durchlauf: l?.durchlauf ?? null, gezeigt, rasterSchritt, wartend: st?.wartend ?? null});
      // Steht der Kopf im Kreis und liegt der ganz im klingenden Muster, misst eine Aufnahme ihre Runden daran.
      const k = an ? st.kopf.kreis() : null, ab = k && wo.klingtTick !== null ? l.tick - wo.klingtTick : null;
      if (ab !== null && l.tick >= k.von && l.tick < k.bis && k.von >= ab && k.bis <= ab + (st.folge.find(g => g.muster === wo.klingt)?.laenge ?? 0)) {
        wo.klingtKreis = {von: k.von - ab, bis: k.bis - ab};
      }
      return wo;
    },
  };
}
