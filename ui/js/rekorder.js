// Der Rekorder des Pults sagt, wenn nichts ankommt, und holt das Mikrofon mit einem Klick.
//
//   Kommt am Anfang einer Aufnahme zwei Sekunden lang nichts an, steht das in der Karte „Aufnahme“, oben neben der laufenden Zeit und im
//   Studio, mit einer Taste daneben. Sobald Ton kommt, ist der Satz weg.
import { erstelleStilleWache, stromVon } from './aufnahme-stille.js';
import { antwortAuf, fragt, klaereMikrofon, oeffneMikrofon, schliesseMikrofon } from './mikrofon.js';
import { Aufnahmequelle, Ereignis, getSettings, neueId, recStop } from './protocol.js';
import { symbol } from './symbole.js';
import { beobachteEreignisse } from './websocket.js';

const { MASTER, MIKROFON, BEIDES, RECHNER } = Aufnahmequelle;
const TASTEN = Object.freeze({ stimme: 'Meine Stimme aufnehmen', anderes: 'Anderes Mikrofon' });
/** So lange sagen Kopf und Studio nach einem Ende oder einem Anfang noch, was ist (ms). In der Karte steht es, bis die nächste Aufnahme beginnt. */
const NACHRUF_MS = 8000;
const NOCHMAL_MS = 2000;
/** So oft hintereinander geht eine Aufnahme nach einem Gerätewechsel weiter. */
const WEITER_HOECHSTENS = 3, HIELT_S = 10;
/** So lange wartet eine unterbrochene Aufnahme auf ein Ausgabegerät (ms). Danach ist niemand mehr da, der das noch will. */
const GEDULD_MS = 60000;
/** So lange nach „beenden“ schickt ein zweiter Druck keinen zweiten Stopp (ms): Die Datei wird noch geschlossen. */
const SCHLIESST_MS = 5000;
/** So lang darf der Name eines Mikrofons unter der Quelle sein: Der Satz soll in einer Zeile bleiben, damit der Knopf darunter nicht wegrückt. */
const NAME_ZEICHEN = 34;
/** Steht im Browser, solange der Rekorder ein Mikrofon offen hält: Auch nach F5 oder einem Neustart geht es dann zu. */
const OFFEN_SCHLUESSEL = 'hades-rekorder-mikrofon';
/** Woran man erkennt, dass nur der Name vergeben ist (`state.rs::pruefe_frei`). */
const VERGEBEN = /gibt es schon/;
/** … und woran, dass gerade das Ausgabegerät wechselt, auch wenn noch kein Bericht es sagt (`state.rs::starte_aufnahmen_mit_kennung`). */
const BAUT_NEU = /wird gerade neu aufgebaut/;

/** Steht der Merker? Ohne Speicher gilt `sonst`. */
function gemerkt(sonst) { try { return globalThis.localStorage.getItem(OFFEN_SCHLUESSEL) === 'ja'; } catch { return sonst; } }

/**
 * Der Ablauf, ohne DOM. `starte(quelle, name, vonSelbst)` schickt `recStart` und nennt seine Nummer (`null`: nicht hinausgegangen), `name()` ist
 * der Wunschname, `automatik()` sagt, ob ein Deck die Aufnahme beginnt, und `zuSehen()`, ob jemand die Karte vor sich hat. `geaendert()` wird
 * gerufen, wenn etwas neu zu zeigen ist, `unterbrochen(pfade)`, wenn ein Gerätewechsel diese Dateien schloss, und `abgeschlossen(pfade)`, wenn es
 * danach nicht weitergeht.
 */
export function erstelleRekorder({ sende, starte, name, quelle, automatik = () => false, zuSehen = () => true, geaendert = () => {}, unterbrochen = () => {}, abgeschlossen = () => {}, uhr = () => performance.now() }) {
  const frage = fragt(sende), wache = erstelleStilleWache();
  let audio = null, mic = null, geraete = null, gefragtUm = -Infinity;
  /** Wofür gerade ein Mikrofon aufgeht: `'quelle'` (ein Klick auf `gewaehlt`), `'start'` (für eine Aufnahme), `'taste'` (die am Hinweis), sonst
   * `null`. `fragtNoch`: Noch steht nicht fest, welches. */
  let baut = null, fragtNoch = false, gewaehlt = MASTER;
  /** `menue`: Er wartet auch auf die Antwort im Menü. */
  let bestellt = null;
  /** `eigen`: Der Rekorder hat das Mikrofon geöffnet und schließt es wieder. */
  let eigen = gemerkt(false), benutzt = false, damit = false, womit = null;
  /** Was der Rekorder selbst am Mikrofon tat, gilt, bis zwei Berichte da sind: Der erste kann noch von davor sein (`statusbild.rs`: ein Bild je
   * Takt für alle Fenster). `geht`: Das Schließen ist unterwegs; vor `wiederUm` fragt er nicht noch einmal. */
  let soll = null, seither = 0, geht = false, wiederUm = -Infinity;
  /** `kommt`: Ein Start ist hinaus, und noch kein Bericht zeigt ihn. `mitQuelle`: woraus. */
  let kommt = null, mitQuelle = MASTER, meine = null, gewollt = null, gewolltUm = -Infinity, vorbei = null, vorAbriss = null;
  /** Was wartet, bis das Ausgabegerät gewechselt hat: `{ q, geraet, seit, neu }`. `geraet`: Nur mit diesem Mikrofon geht es weiter. */
  let weiter = null, weiterZahl = 0, fortNr = null, wechselteEben = false;
  /** Die Dateien der letzten Aufnahme von hier, und was davor schon dazugehörte. */
  let meinePfade = [], teile = [];
  let absage = '', nachher = null, zuBeginn = null, obenBis = 0, gezeigt = '', gedrueckt = null, warTot = false;

  function halte(an) {
    eigen = an; benutzt = false;
    try { if (an) globalThis.localStorage.setItem(OFFEN_SCHLUESSEL, 'ja'); else globalThis.localStorage.removeItem(OFFEN_SCHLUESSEL); } catch {  }
  }
  const offen = () => soll ?? (mic?.aktiv === true);
  const zahl = () => (geraete ?? []).filter((g) => g.nutzbar !== false).length;
  const mikrofonDa = () => offen() || geraete === null || zahl() > 0;
  const holt = () => baut === 'start' || baut === 'taste' || (baut !== null && bestellt !== null);
  /** Die Engine meldet einen Wechsel mindestens eine Sekunde, bevor sie die Aufnahme schließt (`neuaufbau.rs`). */
  const wechselt = () => audio?.neuaufbau?.laeuft === true;

  // ── Was dasteht ─────────────────────────────────────────────────────────────────────────────────────────────
  const nachruf = (kopf, dazu, taste = null) => { nachher = { kopf, dazu, taste }; obenBis = uhr() + NACHRUF_MS; };
  const laeuftNicht = (satz, q = MIKROFON) => nachruf('Die Aufnahme läuft nicht.', satz, q === MASTER ? null : 'stimme');
  const amAnfang = (kopf, dazu, ruhig = false) => { zuBeginn = { kopf, dazu, taste: null, ruhig }; obenBis = uhr() + NACHRUF_MS; };
  const nurMusik = () => amAnfang('Aufgenommen wird nur die Musik.', absage || 'Deine Stimme ist nicht dabei.');
  const gesichert = () => (teile.length ? ' Bis dahin ist sie gesichert.' : '');
  /** Schreibt die Engine nichts mehr, obwohl sie noch läuft: weil sie es selbst sagt, oder weil die Zeit steht. Beim Mikrofon heißt das meist nur, dass
   * von ihm nichts kommt; das sagt ein anderer Satz. */
  function tot() {
    const { nr, quelle: q, still, weg, steht } = wache.stand();
    return nr !== null && !wechselt() && (audio?.aufnahmeFehler != null || (steht && !weg && !(still && q !== MASTER)));
  }
  /** Kommt in der laufenden Aufnahme nichts oder nichts mehr an? */
  const fehlt = () => { const { nr, still, weg } = wache.stand(); return still || weg || tot() || (nr !== null && wechselt()); };

  /**
   * Was zu sagen ist: `{ kopf, dazu, taste, wartet?, ruhig? }`, sonst `null`. `wartet`: Die Taste ist gedrückt und bleibt an ihrem Platz, bis es
   * offen ist; `ruhig`: Das ist keine Warnung.
   */
  function hinweis() {
    if (baut === 'taste' && !fragtNoch) return { kopf: 'Mikrofon geht auf …', dazu: '', taste: gedrueckt, wartet: true, ruhig: true };
    const { nr, still, weg, quelle: q } = wache.stand(), unsere = nr === meine, taste = (t) => (unsere ? t : null), anderes = zahl() > 1 ? 'anderes' : null;
    if (weiter?.neu) return { kopf: 'Die Aufnahme beginnt gleich.', dazu: 'Das Ausgabegerät wechselt gerade.', taste: null };
    if (weiter || (nr !== null && wechselt())) return { kopf: 'Die Aufnahme ist unterbrochen.', dazu: `Das Ausgabegerät wechselt.${weiter || unsere ? ' Gleich geht sie weiter.' : ''}`, taste: null };
    const h = tot() ? { kopf: 'Es wird nichts mehr aufgenommen.', dazu: 'Beende sie. Was bis hierher kam, ist gesichert.', taste: null }
      : weg ? { kopf: 'Das Mikrofon ist weg.', dazu: absage || (q === BEIDES && unsere ? 'Die Taste beginnt eine neue Datei.' : 'Ab hier fehlt deine Stimme.'), taste: taste(anderes ?? 'stimme') }
        : !still ? (nr === null ? nachher : null)
          : q === MASTER ? { kopf: 'Hier kommt nichts an.', dazu: absage || 'Aufgenommen wird, was DJ HADES spielt.', taste: taste('stimme') }
            : { kopf: 'Vom Mikrofon kommt noch nichts an.', dazu: absage || 'Sprich hinein. Bleibt es so, ist es vielleicht stumm geschaltet.', taste: taste(anderes) };
    return h && baut ? { ...h, wartet: true } : h;
  }
  /** Dasselbe für Kopf und Studio. Dort vergeht, was nur kurz gilt; dafür steht am Anfang einer Aufnahme da, was in der Karte schon die Quelle zeigt. */
  function oben() {
    const laeuft = wache.stand().nr !== null, kurz = uhr() < obenBis || weiter !== null;
    if (laeuft && !fehlt() && baut !== 'taste') return kurz ? zuBeginn : null;
    return laeuft || kurz || (baut === 'taste' && !fragtNoch) ? hinweis() : null;
  }
  function melde() {
    const jetzt = JSON.stringify([hinweis(), oben(), baut, fragtNoch, bestellt !== null, weiter !== null, absage, fehlt(), offen()]);
    if (jetzt === gezeigt) return;
    gezeigt = jetzt;
    geaendert();
  }

  // ── Das Mikrofon ────────────────────────────────────────────────────────────────────────────────────────────
  /** Das eigene Mikrofon bleibt nur offen, solange es jemand braucht. Sonst geht es zu, auch wenn der Bericht gerade keines nennt: Vielleicht geht es
   * noch auf. */
  function pruefeMikrofon() {
    const war = damit, laeuft = audio?.aufnahmeLaeuft === true, q = quelle.ist();
    damit = laeuft && (audio.aufnahmeQuelle === MIKROFON || audio.aufnahmeQuelle === BEIDES);
    if (damit) { benutzt = true; womit = mic?.geraet ?? womit; }
    else if (war && gemerkt(eigen)) eigen = benutzt = true;
    if (!geht && soll !== null && (seither += 1) >= 2) soll = null;
    // Eine Aufnahme braucht es, ein Deck, das gleich „beides“ aufnimmt, wer sich mithört, und wer vor einer Aufnahme in der Karte einpegelt.
    const gebraucht = damit || kommt !== null || weiter !== null || (q === BEIDES && automatik()) || mic?.mithoerenAnlage || mic?.mithoerenKopfhoerer || (!laeuft && !benutzt && q !== MASTER && zuSehen());
    if (!eigen || gebraucht || baut || geht || soll !== null || uhr() < wiederUm) return;
    // Wählte jemand in einem anderen Fenster eines in den Einstellungen, gehört es jetzt ihnen.
    if (gemerkt(true)) void schliesse(); else halte(false);
  }
  /** Gemerkt bleibt es, bis die Engine das Schließen bestätigt; sagt sie ab, fragt der Rekorder noch einmal. */
  async function schliesse() {
    geht = true; soll = false;
    const istZu = await schliesseMikrofon(frage);
    geht = false; seither = 0;
    if (istZu && !wechselt()) halte(false); else { soll = null; wiederUm = uhr() + NOCHMAL_MS; }
    melde();
  }

  /** Klärt, welches Mikrofon, tut `vor`, öffnet es, falls es zu ist, und tut `dann`. Woran es scheitert, bekommt `schief` als Satz. */
  async function mitMikrofon(knopf, art, { anderes = false, nur = null, tot: istTot = false, vor = () => {}, dann = () => {}, schief }) {
    if (baut) return;
    const setze = (wert, noch = false) => { baut = wert; fragtNoch = noch; melde(); }, warOffen = offen();
    const laufende = () => (audio?.aufnahmeLaeuft ? audio.aufnahmeId : null), dabei = laufende();
    const fertig = (grund) => {
      const los = bestellt?.los;
      bestellt = null;
      if (grund !== null) schief(grund);
      // Begann damit schon eine, braucht es keine zweite.
      if (kommt === null) los?.(grund);
      melde();
    };
    const nimm = async (g, eigenes) => {
      if (baut !== null && !fragtNoch) return;
      if (art !== 'quelle' && (kommt !== null || weiter !== null || (laufende() !== null && laufende() !== dabei))) return;
      setze(art);
      const vorher = eigen;
      let grund = null;
      try {
        await vor();
        if (g) {
          // Ein anderes statt des laufenden gehört dem, dem das laufende gehörte: den Einstellungen oder dem Rekorder. Gemerkt wird es vor dem Öffnen:
          // Lädt die Seite neu, während es aufgeht, schließt es die nächste.
          if (anderes && warOffen ? eigen : eigenes) halte(true);
          try { await oeffneMikrofon(frage, g); } catch (e) { if (!e.ungewiss) halte(vorher); throw e; }
          soll = true;
        }
        absage = '';
        await dann();
      } catch (e) { grund = e?.message ?? String(e); }
      setze(null); seither = 0;
      fertig(grund);
    };
    bestellt = null;
    setze(art, true);
    let grund = null;
    try { await klaereMikrofon(frage, { knopf, anderes, nur, tot: istTot, sage: (satz) => { grund = satz; }, nimm }); } catch (e) { grund = e?.message ?? String(e); }
    if (fragtNoch) setze(null);
    // Fragt jetzt ein Menü, ist der Rekorder bis zur Antwort frei. Die Musik wartet nicht darauf.
    if (grund !== null) fertig(grund); else if (bestellt && !bestellt.menue) { const { los } = bestellt; bestellt = null; los(''); }
  }

  // ── Eine Aufnahme beginnen ──────────────────────────────────────────────────────────────────────────────────
  /**
   * Beginnt unter dem Wunschnamen. Ist er vergeben, heißt sie `name-2`, `name-3` …: Wer schon singt oder auflegt, sucht keinen neuen. Bis ein
   * Bericht sie zeigt, ändert ein zweiter Druck nichts.
   */
  async function beginneMit(q, vonSelbst, fort = false) {
    const wunsch = name().replace(/\.wav$/i, '');
    mitQuelle = q;
    for (let i = 1; ; i += 1) {
      kommt = -1;
      const vergeben = (satz) => i < 99 && VERGEBEN.test(satz), id = starte(q, i === 1 ? wunsch : `${wunsch}-${i}`, vonSelbst);
      try {
        if (id === null) throw Error('Keine Verbindung zur Engine.');
        const { aufnahmeId = null, pfade = [] } = await antwortAuf(id, { behaelt: (satz) => vergeben(satz) || BAUT_NEU.test(satz) });
        meine = aufnahmeId; meinePfade = pfade; fortNr = fort ? aufnahmeId : null; kommt = 0;
        return;
      } catch (e) {
        if (vergeben(e.message)) continue;
        kommt = null;
        if (!BAUT_NEU.test(e.message)) throw e;
        warte(q, fort);
        return;
      }
    }
  }
  /** Während das Ausgabegerät wechselt, nimmt die Engine keine an. */
  function warte(q, fort) { weiter = { q, geraet: fort ? womit : null, seit: uhr(), neu: !fort }; }
  /** Nimmt `q` auf. Mit `fort` nur dasselbe wie zuvor. */
  function nimmAuf(q, knopf = null, vonSelbst = false, fort = false) {
    if (wechselt()) { warte(q, fort); return; }
    const dann = () => beginneMit(q, vonSelbst, fort), schief = (satz) => ohneStimme(satz, q, fort), nur = fort ? womit : null;
    if (q !== MASTER && !(offen() && (!nur || mic?.geraet === nur))) void mitMikrofon(knopf, 'start', { nur, dann, schief });
    else void dann().catch((e) => schief(e.message)).finally(melde);
  }
  /** Läuft schon eine mit Musik, bleibt sie; gehörte Musik dazu, beginnt sie allein. */
  function ohneStimme(satz, q, fort = false) {
    const { nr, quelle: lief } = wache.stand();
    absage = satz;
    if (nr !== null) { if (lief !== MIKROFON) nurMusik(); } else if (q === BEIDES) nimmAuf(MASTER, null, true, fort); else if (fort) schluss(satz, q === MASTER ? null : 'stimme'); else laeuftNicht(satz, q);
  }

  /** Die Taste am Hinweis. Ist die leere Aufnahme schon zu Ende, beginnt nur die neue. War Musik dabei, bleibt sie dabei. */
  function druecke(knopf) {
    if (baut || kommt !== null || weiter) return undefined;
    gedrueckt = hinweis()?.taste ?? 'stimme';
    const { nr, quelle: lief, weg } = wache.stand(), q = lief === BEIDES || quelle.ist() === BEIDES ? BEIDES : MIKROFON;
    if (nr === null) teile = [];
    // Über die leere ist damit nichts mehr zu sagen: Sie endet ohne Meldung. War etwas darin, gehört es zu dem, was jetzt
    // kommt.
    const beende = async () => {
      nachher = null;
      if (nr === null || wache.stand().nr !== nr) return;
      await frage(recStop(neueId(), nr));
      wache.schliesse(); vorbei = nr; teile.push(...gefuellt(nr));
    };
    // Kommt sie vom Master, geht erst das Mikrofon auf: Klappt das nicht, läuft sie weiter. Eine vom Mikrofon hält es fest und endet zuerst.
    const zuerst = nr !== null && lief !== MASTER;
    return mitMikrofon(knopf, 'taste', { anderes: gedrueckt === 'anderes', tot: weg,
      vor: async () => { if (quelle.ist() === MASTER) quelle.setze(q); if (zuerst) await beende(); }, dann: async () => { if (!zuerst) await beende(); await beginneMit(q, false); },
      schief: (satz) => ohneStimme(satz, q) });
  }

  // ── Eine Aufnahme ist zu Ende ───────────────────────────────────────────────────────────────────────────────
  /** Von den Dateien der Aufnahme `nr` die, in denen etwas ist. */
  function gefuellt(nr, pfade = meinePfade) { const leer = wache.leer(nr); return pfade.filter((p) => !leer.includes(stromVon(p))); }
  /** Nach einer Unterbrechung geht es nicht weiter. */
  function schluss(warum, taste = null) {
    const ersterStart = weiter?.neu === true;
    weiter = null;
    if (ersterStart) { nachruf('Die Aufnahme läuft nicht.', warum, taste); return; }
    nachruf('Die Aufnahme ist zu Ende.', `${warum}${gesichert()}`, taste);
    if (teile.length) abgeschlossen([...teile]);
  }
  /** Wechselt das Ausgabegerät, schließt die Engine jede Aufnahme (`geraetewechsel.rs::nach_ausfall`). Die eigene geht danach weiter. */
  function abgerissen(nr, q, dauer) {
    if (nr !== meine) { nachruf('Die Aufnahme ist zu Ende.', 'Das Ausgabegerät hat gewechselt.'); return; }
    const da = dauer > 0 ? gefuellt(nr) : [];
    teile.push(...da);
    if (da.length) unterbrochen(da);
    if (dauer >= HIELT_S) weiterZahl = 0;
    if (weiterZahl >= WEITER_HOECHSTENS) { schluss('Das Ausgabegerät fällt immer wieder aus.'); return; }
    weiterZahl += 1;
    warte(q, true);
  }
  /** Fehlt etwas darin, steht es da. */
  function zuEnde({ nr, quelle: q, weg, dauer }) {
    vorbei = nr; nachher = zuBeginn = null;
    const leer = wache.leer(nr), taste = zahl() > 1 ? 'anderes' : 'stimme';
    if (nr !== gewollt && wechselteEben) abgerissen(nr, q, dauer);
    else if (q === MASTER && leer.length && !(nr === meine && teile.length)) nachruf('Diese Aufnahme ist leer.', 'Aufgenommen wurde, was DJ HADES spielte.', 'stimme');
    else if (leer.includes('mikrofon')) nachruf(q === BEIDES && leer.length === 1 ? 'Deine Stimme fehlt.' : 'Diese Aufnahme ist leer.', 'Vom Mikrofon kam nichts an.', taste);
    else if (warTot) nachruf('Am Ende fehlt etwas.', 'Es wurde nichts mehr aufgenommen. Bis dahin ist sie gesichert.');
    else if (weg) nachruf('Am Ende fehlt deine Stimme.', 'Das Mikrofon war weg.', taste);
    else if (q === BEIDES && leer.includes('master')) nachruf('Die Musik fehlt.', 'DJ HADES hat nichts gespielt.');
    else if (nr === meine && teile.length) nachruf('Diese Aufnahme liegt in mehreren Dateien.', 'Dazwischen fehlen ein paar Sekunden.');
  }

  const abmelden = beobachteEreignisse((e) => {
    if (e.type === Ereignis.HALLO) {
      // Vielleicht ist auch die Engine neu: Dann zählt sie die Aufnahmen wieder von vorn.
      wache.neueLeitung(); vorAbriss = meine; meine = gewollt = vorbei = fortNr = geraete = kommt = soll = null; wechselteEben = false;
      if (weiter) schluss('Die Verbindung war kurz weg.');
    }
    if (e.type === Ereignis.EINSTELLUNGEN) geraete = e.micGeraete ?? [];
    if (e.type !== Ereignis.STATUS) return undefined;
    audio = e.audio ?? null; mic = e.mic ?? null;
    const ende = wache.nimm(e), { nr, neu, quelle: q } = wache.stand(), laeuft = audio?.aufnahmeLaeuft === true && audio.aufnahmeId !== vorbei;
    if (vorAbriss !== null) { if (!neu && nr === vorAbriss) meine = nr; vorAbriss = null; }
    if (ende) zuEnde(ende);
    if (kommt !== null && laeuft) kommt = null;
    // Bestätigt, und kein Bericht zeigt sie.
    else if (kommt !== null && kommt >= 0 && (kommt += 1) > 2) { kommt = null; if (wechselteEben) abgerissen(meine, mitQuelle, 0); else laeuftNicht('Sie endete gleich wieder.', mitQuelle); }
    if (neu) {
      nachher = zuBeginn = null;
      const fort = nr === fortNr && !absage;
      if (fort) amAnfang('Sie läuft in einer neuen Datei weiter.', 'Das Ausgabegerät hat gewechselt.', true); else if (q === MASTER && quelle.ist() !== MASTER) nurMusik(); else absage = '';
    } else if (laeuft && nr === null) { nachher = null; absage = ''; }
    if (weiter && laeuft) weiter = null;
    if (weiter && uhr() - weiter.seit > GEDULD_MS) schluss('Es ist kein Ausgabegerät da.');
    if (weiter && !wechselt() && !baut && kommt === null) { const { q: mit, neu: ersterStart } = weiter; weiter = null; nimmAuf(mit, null, true, !ersterStart); }
    wechselteEben = wechselt(); warTot = tot();
    pruefeMikrofon();
    melde();
    return undefined;
  });

  return {
    hinweis, oben, druecke, holt, fehlt, abmelden,
    /** In der Karte sagt die Engine selbst, warum sie nichts mehr schreibt (`#rec-fehler`); dort stünde es sonst zweimal. */
    inKarte: () => (tot() && audio?.aufnahmeFehler != null ? null : hinweis()),
    baut: () => baut !== null,
    /** Gleich läuft eine: Ein zweiter Druck ändert daran nichts. */
    beginnt: () => holt() || kommt !== null,
    /** Sie wartet auf das neue Ausgabegerät. Nach aussen läuft sie noch: Der Knopf heißt „Aufnahme beenden“, und `lassEs` tut das. */
    wartet: () => weiter !== null,
    lassEs() {
      if (!weiter) return false;
      if (weiter.neu) weiter = null; else schluss('Das Ausgabegerät hat gewechselt.');
      melde();
      return true;
    },
    /** Jemand drückt hier auf „Aufnahme beenden“; `endet`: Das ist schon unterwegs. */
    beendet() { gewollt = audio?.aufnahmeId ?? null; gewolltUm = uhr(); },
    endet: () => gewollt !== null && audio?.aufnahmeLaeuft === true && audio.aufnahmeId === gewollt && uhr() - gewolltUm < SCHLIESST_MS,
    /** Ein Klick auf eine Quelle. Wahr: Das Mikrofon ist zu und geht damit auf; die Wahl springt um, sobald feststeht, welches. Sie bleibt auch, wenn
     * Windows es nicht hergibt. */
    waehle(q, knopf, anderes = false) {
      nachher = null; absage = '';
      const oeffnet = q !== MASTER && (anderes || !offen());
      if (oeffnet && !baut) { gewaehlt = q; void mitMikrofon(knopf, 'quelle', { anderes, vor: () => quelle.setze(q), schief: (satz) => { absage = satz; } }); }
      melde();
      return oeffnet;
    },
    /** Ein Aufnahmeknopf: der in der Karte nimmt auf, was dort gewählt ist, Kopf und Studio nennen `q`. */
    beginne(knopf, q = baut === 'quelle' ? gewaehlt : quelle.ist()) {
      // Mit dem Druck ist über die vorige nichts mehr zu sagen.
      nachher = null; absage = ''; teile = [];
      if (!baut) nimmAuf(q, knopf);
      else bestellt = { menue: q !== MASTER, los: (grund) => (grund === null || q === MASTER ? nimmAuf(q, knopf) : ohneStimme(grund, q)) };
      melde();
    },
    /** Ein Deck läuft an, und die Aufnahme beginnt von selbst: die Musik sofort, denn sie wartet auf kein Mikrofon. Ist die Stimme gewählt und eines
     * offen, kommt sie in ihre eigene Datei. */
    vonSelbst() {
      if (kommt !== null || weiter) return;
      if (!baut) { absage = ''; teile = []; }
      const auf = () => nimmAuf(quelle.ist() !== MASTER && offen() ? BEIDES : MASTER, null, true);
      if (!baut) { auf(); return; }
      const los = bestellt?.los ?? (baut === 'quelle' ? auf : () => {});
      bestellt = { menue: false, los: (grund) => { if (grund === null) los(null); else if (wache.stand().nr === null) { absage = grund; nimmAuf(MASTER, null, true); } } };
    },
    /** Der Satz unter der Quelle, und ob „Mikrofon“ und „beides“ überhaupt gehen. Er steht immer da, damit der Knopf darunter nie wegrückt. */
    quelleLage() {
      const laufend = audio?.aufnahmeLaeuft ? audio.aufnahmeQuelle : null, q = laufend ?? quelle.ist(), g = mic?.geraet ?? '';
      const satz = baut && !fragtNoch ? 'Mikrofon geht auf …'
        : !laufend && !mikrofonDa() ? 'Kein Mikrofon gefunden. Schließ eines an.'
          : !nachher && absage ? absage
            : (laufend && fehlt()) || weiter ? 'Läuft eine Aufnahme, steht ihre Quelle fest.'
              : q === MASTER ? 'Nimmt auf, was DJ HADES spielt.' : q === RECHNER ? 'Nimmt auf, was am Rechner klingt.'
                : !laufend && !offen() ? 'Das Mikrofon geht auf, sobald du aufnimmst.'
                  : `Nimmt ${q === BEIDES ? 'Musik und Stimme' : 'deine Stimme'} auf${g ? `: ${g.length > NAME_ZEICHEN ? `${g.slice(0, NAME_ZEICHEN - 1)}…` : g}` : '.'}`;
      return { satz, mikrofon: mikrofonDa() };
    },
    siehNach() {
      if (mikrofonDa() || uhr() - gefragtUm < NOCHMAL_MS) return;
      gefragtUm = uhr();
      sende(getSettings(neueId()));
    },
    gehoertEinstellungen() { halte(false); },
    /** Dieses Fenster geht zu oder lädt neu. */
    fensterZu() { if (eigen) void schliesseMikrofon(frage); },
    /** Was von der Aufnahme `nr` da ist: von diesen Dateien die, in denen etwas ist, und davor, was vor einer Unterbrechung schon dazugehörte. */
    gefuellt: (nr, pfade) => [...(nr === meine ? teile : []), ...gefuellt(nr, pfade)],
    /** Dasselbe für das Band im Studio: `{ satz, taste, druck }`, sonst `null`. Mit `druck` geht es allem vor: Jetzt lässt sich noch etwas retten. */
    band() { const h = oben(); return h && { satz: `${h.kopf} ${h.dazu}`.trim(), taste: TASTEN[h.taste] ?? null, druck: h.taste || fehlt() || weiter ? druecke : null }; },
  };
}

/** Baut den Hinweis in `platz`: Zeichen, zwei Zeilen, Taste. Antwort: die Funktion, die ihn stellt. */
function baueHinweis(platz, druecke) {
  const neu = (art, klasse = '') => Object.assign(document.createElement(art), { className: klasse });
  const satz = neu('p', 'rec-still-satz'), kopf = neu('b'), dazu = neu('span'), taste = neu('button', 'knopf rec-still-taste'), wort = neu('span');
  taste.type = 'button';
  satz.append(kopf, dazu);
  taste.append(symbol('mikro', 14), wort);
  platz.append(symbol('warnung', 16), satz, taste);
  taste.addEventListener('click', () => void druecke(taste));
  return (h) => {
    if (platz.hidden !== !h) platz.hidden = !h;
    if (!h) return;
    const ruhig = String(h.ruhig === true);
    if (platz.dataset.ruhig !== ruhig) platz.dataset.ruhig = ruhig;
    for (const [e, text] of [[kopf, h.kopf], [dazu, h.dazu], [wort, TASTEN[h.taste] ?? '']]) if (e.textContent !== text) e.textContent = text;
    if (taste.hidden !== !h.taste) taste.hidden = !h.taste;
    if (taste.disabled !== !!h.wartet) taste.disabled = !!h.wartet;
  };
}

/** Der Rekorder mit seinen zwei Plätzen, in der Karte und im Kopf. Der rote Knopf und die Lampe werden bernsteinfarben, solange nichts ankommt. */
export function ruesteRekorder({ karte, kopf, geaendert = () => {}, ...anschluss }) {
  let inKarte = null, imKopf = null;
  const rekorder = erstelleRekorder({ ...anschluss, geaendert() {
    inKarte?.(rekorder.inKarte()); imKopf?.(rekorder.oben());
    const still = String(rekorder.fehlt());
    for (const id of ['rec-lampe', 'kopf-aufnahme', 'studio-aufnahme']) { const e = document.getElementById(id); if (e && e.dataset.still !== still) e.dataset.still = still; }
    geaendert();
  } });
  if (karte) inKarte = baueHinweis(karte, rekorder.druecke);
  if (kopf) imKopf = baueHinweis(kopf, rekorder.druecke);
  globalThis.addEventListener?.('pagehide', () => rekorder.fensterZu());
  return rekorder;
}
