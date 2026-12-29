// „Behalten“ und Fahrtschleife.
import { CLUB_NAME, CLUB_REGLER, clubKennung } from './clubfilter-fahrt.js';
import { wertZuAnteil } from './geraet-katalog.js';
import { fahrtBahn, fahrtWertBei } from './geraet-fahrtwert.js';
import { bahnenImMuster, musterSicht } from './geraet-musterklang.js';
import { PEGEL_PARAM, liveAufraeumen, liveBefehle, liveSetzen, spurVon, spurVonStimme, spurWert, vorschauMelden } from './geraet-regler.js';
import {
  TAKTLAENGEN, alsBewegungen, alsPeriode, alteFahrt, bewegungenEinsetzen, fahrtRaum, fensterFuer, griffStueck, kreisRunde, ohneLuecken, ortFortsetzen,
  rest, schlaegeRasten, schleifenAm, schleifenBeenden, schleifenVersatz, strecken, wertBei,
} from './fahrt-rechnung.js';
import { istStufig } from './fahrt-abschnitt.js';
import { kettenfahrtFuehrt } from './kettenfahrt.js';
import { PUNKTE_MAX } from './fahrt-grenzen.js';
import { fahrtLokal, vermerke } from './fahrt-tat.js';
import { VERGLEICH, fxAus, fxKennung, fxParam } from './effekt-fahrt.js';
import { bewegungPeriode, bewegungWert, erkenne, laengeSperre } from './regler-bewegung.js';
import { fahrbareRegler, fahrtKennung, text as wertText } from './seq-fahrt-modell.js';
import { bpmVon } from './muster-tempo.js';
import { geraeteListe } from './seq-geraete-rack.js';
import { fahrtMerken } from './rack-fahrt.js';
import { symbol } from './symbole.js';
import { imDialog } from './tastenrecht.js';

const RING_TAKTE = 8;
/** Kleinste Bewegung, die etwas gilt (Anteil des Reglerwegs), und die einer Fahrtschleife. */
const MERKLICH = 0.02, SCHLEIFE_AB = 0.04;
/** So lange wartet eine Fahrtschleife auf eine andere Länge, bevor sie ins Projekt geht. */
const RUHE_MS = 1500;
/** Höchstens so viele Regler je Bild; mehr teilen sich die Bilder (Ratengrenze der Engine 1200 je Sekunde). */
const JE_BILD = 12;
/** So lange ist ein Befehl unterwegs, bis er wirkt: Leitung, der laufende Block und das Gleiten der Engine von Live-Wert zu Live-Wert. */
const WEG_MS = 42;
/** Nach dem Übergeben an die Fahrt bekommt die Engine den gespeicherten Wert zurück; dann blendet dort nichts mehr. */
const NACHTRAG_MS = 120;

const uhr = () => performance.now();
const baue = (art, klasse, text = null) => { const e = document.createElement(art); if (klasse) e.className = klasse; if (text !== null) e.textContent = text; return e; };
const istTextfeld = (e) => { const z = e.target; return z instanceof HTMLElement && (z.isContentEditable || z.matches?.('textarea,select,input:not([type=range]):not([type=checkbox]):not([type=radio]):not([type=button])')); };
const takteText = (n) => (n === 1 ? '1 Takt' : `${n} Takte`);
const laengeText = (ticks, ppq) => { const s = Math.round(ticks / ppq); return ticks < ppq ? `1/${Math.round(4 * ppq / ticks)}` : s % 4 === 0 ? takteText(s / 4) : s === 1 ? '1 Schlag' : `${s} Schläge`; };
const wenigerBewegung = () => globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true;

/** `platz` ist das Element, das den Knopf trägt: ein fester Platz, unter dem nichts liegt. */
export function ruesteFahrtAufnahme({ karte, platz, editor, sende, katalog }) {
  const { schreibweg, ort } = editor;
  /** Der laufende Abschnitt: `{ muster, abs, tick, zeit, luecke, kreis }`; ein anderes Muster oder ein Sprung beginnt einen neuen. */
  let lage = null;
  /** Aufzeichnung je Regler: `spur|kennung` → `{ schluessel, spur, spuren, kennung, param, geraet, vor, war, grund, punkte }`. */
  const ring = new Map();
  let ringMuster = null;
  let gruppe = null;            // { anfang, letzte, gespielt, kreis } der jüngsten zusammenhängenden Bewegung
  /** Was die Oberfläche gerade selbst spielt: `schluessel` → `{ e, muster, f(abs), griff, gesendet, imTakt }`. */
  const spielt = new Map();
  /** Fahrtschleifen, die noch nicht im Projekt stehen: `schluessel` → `{ e, periode | bewegung, weite, start, muster }`. Eine Form
   * (`bewegung`, siehe `regler-bewegung.js`) rechnet ihre Periode erst, wenn sie ins Projekt geht. */
  const schleifen = new Map(), schleifenHoerer = new Set();
  /** Kennung der Bahn → die Form, die er hineinschrieb. Auf einem Schalter fahren Rampe und Treppe dasselbe. */
  const geschrieben = new Map();
  /** Die Form einer Schleife, frei oder aus dem Projekt gelesen (`alsBewegungen`); `null`: von Hand gedreht. */
  function formVon(s, param) {
    const da = s.bewegung ?? geschrieben.get(Object.values(s.war ?? {})[0]);
    return da?.weite === s.weite ? da : erkenne(s.periode, s.weite, param);
  }
  let platte = null;            // die offene Leuchtspur
  let eigen = false, bildNr = 0, bildWunsch = 0, schreibZeit = 0, warteAufPlan = null, grenzeJetzt = PUNKTE_MAX;

  const projekt = () => schreibweg?.projekt?.() ?? null;
  const jetztOrt = () => ort.aktuell();
  const musterVon = (p, id) => p?.patterns?.find((m) => m.id === id) ?? null;
  const laengeVon = (p, id) => musterVon(p, id)?.length?.tick ?? 0;
  const ppqVon = (p) => p?.ppq ?? 960;
  const taktVon = (p) => 4 * ppqVon(p);
  // Aufgenommen wird, was klingt; ein Muster kann ein eigenes Tempo tragen.
  const tempoVon = (p) => bpmVon(p, 'global', jetztOrt()?.klingt) * ppqVon(p) / 60000;
  /** So viele Ticks ist die Engine dem Gehörten voraus, wenn ein Befehl von jetzt bei ihr wirkt. */
  const voraus = () => ((jetztOrt()?.versatzMs ?? 0) + WEG_MS) * tempoVon(projekt());

  // ── Stelle ────────────────────────────────────────────────────────────────────────────────────────────

  /** Zählt die gehörte Stelle weiter; null, solange nichts klingt. */
  function stelle(p = projekt()) {
    const o = jetztOrt();
    if (!p || !o?.spielt || !o.klingt || !Number.isFinite(o.klingtTick)) return null;
    const kreis = o.kreis ?? null;
    lage = { ...ortFortsetzen(lage, { muster: o.klingt, tick: o.klingtTick, laenge: laengeVon(p, o.klingt), zeit: uhr(), tempo: tempoVon(p), kreis }), kreis };
    return lage;
  }

  // ── Ring ──────────────────────────────────────────────────────────────────────────────────────────────

  /**
   * Regler hinter einer Spur und Kennung, mit Namen und Farbe; null, wenn der Katalog ihn nicht kennt oder er nie fährt. Was fahren kann,
   * sagt der Klang, den die Spur in diesem Muster hat: Eine Kick, die nur hier gezeichnet ist, hat hier ihre Punkte.
   */
  function beschreibe(p, spur, kennung, muster) {
    if (CLUB_REGLER[kennung]) return { param: CLUB_REGLER[kennung], geraet: CLUB_NAME };
    const k = katalog?.();
    const t = spurVon(musterSicht(p, muster), spur), fx = fxAus(kennung);
    const param = fx ? fxParam(p, spur, fx) : kennung === 'pegelDb' ? PEGEL_PARAM : fahrbareRegler(k, t).find((x) => x.id === kennung);
    if (!t || !param) return null;
    const g = geraeteListe(p).find((x) => (x.rollen ?? []).some((r) => r.spur === spur));
    const einzeln = (g?.rollen ?? []).filter((r) => r.spur).length < 2;
    return { param, geraet: einzeln ? g?.name ?? t.name : t.name };
  }

  /** Der Wert, den man vor dem Griff hörte: die Fahrt an dieser Stelle, sonst der gespeicherte Wert des Musters. */
  function wertVorher(p, muster, spur, kennung, param, tick) {
    const bahn = fahrtBahn(p, spur, kennung, muster);
    return (bahn && fahrtWertBei(bahn, param, tick)) ?? spurWert(musterSicht(p, muster), spur, kennung) ?? param.vorgabe;
  }

  /** Jeder gesendete Befehl der Oberfläche; nur Reglerbewegungen am globalen Sequenzer zählen. */
  function gesendet(b) {
    if (eigen || b?.[VERGLEICH]) return false;
    if (b) aufzeichnen(b);
    return true;
  }
  function aufzeichnen(b) {
    // Ein Effektregler einer Stimme zählt wie ein Geräteregler; Schrittbilder und Wahlen fahren nicht.
    if (b.type === 'effektParam') {
      if (b.ziel?.art !== 'stimme') return;
      b = { type: 'seqGeraetParam', stimme: b.ziel.stimme, seqDeck: b.ziel.seqDeck, param: fxKennung(b.effekt, b.param), wert: b.wert, griff: b.griff };
      if (!spielt.has(`${projekt()?.globalSequencer?.trackIds?.[b.stimme]}|${b.param}`) && !fxParam(projekt(), projekt()?.globalSequencer?.trackIds?.[b.stimme], fxAus(b.param))) return;
    }
    // Der Clubfilter fährt am Sequenzer selbst. „Mitte auf 1“ trägt `start` und ist keine Bewegung der Hand.
    const club = b.type === 'seqMixRegler' && !b.start && !!CLUB_REGLER[b.regler] && !kettenfahrtFuehrt(projekt(), [clubKennung(projekt())], b.regler, editor.kettenLage?.());
    if ((!club && b.type !== 'seqGeraetParam' && b.type !== 'seqStimmeGain') || (b.seqDeck && b.seqDeck !== 'global')) return;
    const wert = b.type === 'seqStimmeGain' ? b.gainDb : b.wert;
    if (!Number.isFinite(wert)) return;
    const p = projekt();
    const kennung = b.type === 'seqStimmeGain' ? 'pegelDb' : club ? b.regler : b.param;
    const spur = p && (club ? clubKennung(p) : spurVonStimme(p, String(b.stimme)));
    if (!spur) return;
    const schluessel = `${spur}|${kennung}`;
    const spuren = [...new Set([spur, ...(b.stimmen ?? []).map((s) => spurVonStimme(p, String(s))).filter(Boolean)])];
    const geerbt = b.griff !== false && spielt.size ? uebergebenAnHand(spuren, kennung) : null;
    const l = stelle(p);
    if (!l || platte) return;
    if (l.neu || ringMuster !== l.muster) { ring.clear(); gruppe = null; ringMuster = l.muster; }
    let e = ring.get(schluessel);
    if (!e) {
      const was = beschreibe(p, spur, kennung, l.muster);
      if (!was) return;
      const vor = wertVorher(p, l.muster, spur, kennung, was.param, l.tick), sicht = musterSicht(p, l.muster);
      e = { schluessel, spur, spuren, kennung, ...was, vor, war: {}, grund: {}, punkte: [{ t: l.abs - 1, w: vor, davor: true }] };
      for (const s of spuren) {
        e.war[s] = geerbt?.war[s] ?? bahnenImMuster(p, [s], kennung, l.muster)[0] ?? null;
        e.grund[s] = geerbt?.grund[s] ?? spurWert(sicht, s, kennung);
      }
      ring.set(schluessel, e);
    }
    const letzter = e.punkte.at(-1);
    if (letzter.w === wert && b.griff !== false) return;
    // Erst eine echte Pause ist eine Stufe; ein Ruckler der Oberfläche ist keine, und die Naht eines Kreises auch nicht.
    const gespielt = l.abs - l.luecke;
    if (gespielt - (e.gespielt ?? gespielt) > 600) e.punkte.push({ t: l.abs - 1, w: letzter.w });
    e.gespielt = gespielt;
    if (e.punkte.at(-1).t >= l.abs) e.punkte.at(-1).w = wert;
    else e.punkte.push({ t: l.abs, w: wert });
    const takt = taktVon(p);
    if (letzter.w !== wert) {
      if (!gruppe || gespielt - gruppe.gespielt > takt) gruppe = { anfang: l.abs };
      Object.assign(gruppe, { letzte: l.abs, gespielt, kreis: l.kreis });
    }
    // Der Ring: was mehr als acht Takte hinter der letzten Bewegung liegt, fällt heraus (ein Stützpunkt bleibt). Im Kreis
    // bleibt die Runde davor, sie liegt eine Musterlänge zurück.
    const ab = l.abs - (l.kreis ? Math.max(RING_TAKTE * takt, laengeVon(p, l.muster)) : RING_TAKTE * takt);
    while (e.punkte.length > 2 && e.punkte[1].t < ab) e.punkte.shift();
    if (e.punkte.length > 6000) e.punkte = e.punkte.filter((_, i) => i % 2 === 0 || i > e.punkte.length - 200);
    knopfZeigen();
    bildBestellen();
  }

  /** Lief die jüngste Bewegung über das Ende eines Kreises, liegt sie auf eine Runde gelegt da; sonst `null`. */
  function runde() {
    const p = projekt(), r = gruppe?.kreis && p ? kreisRunde(gruppe, gruppe.kreis, laengeVon(p, ringMuster)) : null;
    return r && { ...r, ring: [...ring.values()].map((e) => ({ ...e, punkte: r.falte(e.punkte) })) };
  }

  function bewegte(von = -Infinity, bis = Infinity, ab = MERKLICH, quelle = ring.values()) {
    const heraus = [];
    for (const e of quelle) {
      let min = 1, max = 0;
      const nimm = (w) => { const a = wertZuAnteil(e.param, w); if (a < min) min = a; if (a > max) max = a; };
      if (von > -Infinity) nimm(wertBei(e.punkte, von, null, true));
      for (const q of e.punkte) if (q.t >= von && q.t < bis) nimm(q.w);
      if (max - min >= ab) heraus.push({ e, weg: max - min });
    }
    return heraus.sort((a, b) => b.weg - a.weg).map((x) => x.e);
  }

  // ── Selbst spielen ────────────────────────────────────────────────────────────────────────────────────

  const zeige = (e, wert) => { for (const s of e.spuren) liveSetzen(s, e.kennung, wert, 'fahrt'); };
  // Bis das Projekt es trägt, folgen die Knöpfe dem, was von hier aus klingt.
  vorschauMelden((spur) => (spielt.size ? [...spielt.values()].filter((s) => s.griff && s.e.spuren.includes(spur)).map((s) => [s.e.kennung, s.gezeigt ?? s.gesendet]) : null));
  /** `zeigen: false`: Was am Regler steht, kommt eigens; er zeigt, was man hört, und das ist im Takt nicht, was gerade hinausgeht. */
  function schicke(e, wert, griff, zeigen = true) {
    const p = projekt();
    if (!p) return;
    eigen = true;
    try { for (const b of liveBefehle(p, e.spuren, e.kennung, wert, griff)) sende(b); }
    finally { eigen = false; }
    if (zeigen && (griff === false || (bildNr & 1) === 0)) zeige(e, wert);
  }

  /** Der gespeicherte Wert des Musters gilt wieder, an jeder Stimme ihr eigener; gleiche gehen in einem Befehl hinaus. `los`: Der Griff
   * endet damit; sonst hat er schon geendet, und der Wert liegt still unter der Fahrt. */
  function zurueckgeben(e, muster, spuren, griff, los = true) {
    const sicht = musterSicht(projekt(), muster), je = new Map();
    for (const spur of spuren) {
      const w = spurWert(sicht, spur, e.kennung) ?? e.vor;
      je.set(w, [...(je.get(w) ?? []), spur]);
    }
    for (const [w, liste] of je) {
      if (griff) schicke({ ...e, spuren: liste }, w, los ? false : undefined);
      for (const spur of liste) liveSetzen(spur, e.kennung, w, 'fahrt');
    }
  }

  /** Lässt einen Regler los, den die Oberfläche selbst bewegt hat. */
  function loslassen(schluessel) {
    const s = spielt.get(schluessel);
    if (!s) return;
    spielt.delete(schluessel);
    zurueckgeben(s.e, s.muster, s.e.spuren, s.griff);
    const p = projekt();
    if (p) liveAufraeumen(p);
  }

  /**
   * Die Schleife steht jetzt als Fahrt im Projekt und führt genau hier weiter. Losgelassen wird darum bei dem Wert, der gerade gilt:
   * Die Engine blendet vierzig Millisekunden von ihm zur Fahrt, und mit dem gespeicherten knickte der Klang so lange zu ihm hin. Der
   * kommt nach, sobald die Fahrt führt; er gilt, wo keine fährt.
   */
  function uebergeben(schluessel) {
    const s = spielt.get(schluessel), kennung = s?.e.kennung;
    if (!s?.griff || s.gesendet === null || kennung === 'pegelDb' || CLUB_REGLER[kennung] || fxAus(kennung)) { loslassen(schluessel); return; }
    spielt.delete(schluessel);
    schicke(s.e, s.gesendet, false, false);
    // Am Knopf steht ab jetzt, was die Fahrt spielt; in der Tafel der Live-Werte liegt nichts mehr.
    zurueckgeben(s.e, s.muster, s.e.spuren, false);
    liveAufraeumen(projekt());
    setTimeout(() => { if (!spielt.has(schluessel) && projekt()) { zurueckgeben(s.e, s.muster, s.e.spuren, true, false); liveAufraeumen(projekt()); } }, NACHTRAG_MS);
  }

  /** Die Hand fasst diese Stimmen eines Reglers an. */
  function uebergebenAnHand(spuren, kennung) {
    const geerbt = { war: {}, grund: {} };
    for (const [k, s] of [...spielt]) {
      if (s.e.kennung !== kennung || !s.e.spuren.some((x) => spuren.includes(x))) continue;
      const uebrige = s.e.spuren.filter((x) => !spuren.includes(x)), frei = schleifen.get(k);
      spielt.delete(k);
      if (!frei) {
        platte?.weglassen(k);
        zurueckgeben(s.e, s.muster, uebrige, s.griff);
        continue;
      }
      schleifen.delete(k);
      Object.assign(geerbt.war, s.e.war);
      Object.assign(geerbt.grund, s.e.grund);
      if (uebrige.length) {
        const neu = `${uebrige[0]}|${kennung}`, e = { ...s.e, schluessel: neu, spur: uebrige[0], spuren: uebrige };
        schleifen.set(neu, { ...frei, e, unterwegs: false });
        spielt.set(neu, { ...s, e });
      }
      lichterZeichnen();
      blaseSchliessen();
    }
    return geerbt;
  }

  function spieleBild(l, p) {
    if (!spielt.size) return;
    const alle = [...spielt.values()];
    const teile = Math.ceil(alle.length / JE_BILD);
    alle.forEach((s, i) => {
      if (teile > 1 && i % teile !== bildNr % teile) return;
      const klingt = l && l.muster === s.muster;
      if (!klingt) {
        // Musik steht oder ein anderes Muster klingt: Die Zeile der Engine gehört ihm.
        if (s.griff) { s.griff = false; s.gesendet = s.gezeigt = null; zurueckgeben(s.e, s.muster, s.e.spuren, true); }
        return;
      }
      const w = s.f(l.abs + (s.imTakt ? voraus() : 0)), weit = (a, b) => (b ?? null) === null || Math.abs(wertZuAnteil(s.e.param, a) - wertZuAnteil(s.e.param, b)) >= 0.0004;
      if (!Number.isFinite(w)) return;
      if (!s.griff || weit(w, s.gesendet)) { s.griff = true; s.gesendet = w; schicke(s.e, w, true, !s.imTakt); }
      if (!s.imTakt || (bildNr & 1) === 1) return;
      const hier = s.f(l.abs);
      if (weit(hier, s.gezeigt)) { s.gezeigt = hier; zeige(s.e, hier); }
    });
  }

  // ── Schreiben ─────────────────────────────────────────────────────────────────────────────────────────

  const fahrtTat = (rumpf) => schreibweg.tat({ tat: 'fahrtSetzen', ...rumpf }, fahrtLokal(rumpf));

  /**
   * Schreibt Fahrten in ein Muster: `was` ist `[{ e, periode, weite, versatz, art, schleife }]`. Eine Tat, ein
   * Rückgängig-Schritt. Kennt die Engine eine kleinere Punktgrenze, wird gröber ausgedünnt statt abgebrochen.
   */
  async function schreibe(muster, was) {
    const einmal = () => fahrtTat(bewegungenEinsetzen(projekt(), muster, was, fahrtKennung, grenzeJetzt));
    try { await einmal(); }
    catch (fehler) {
      const m = /h(?:oe|ö)chstens (\d+) sind erlaubt/.exec(String(fehler?.message ?? ''));
      if (!m || Number(m[1]) >= grenzeJetzt) throw fehler;
      grenzeJetzt = Number(m[1]);
      await einmal();
    }
    fahrtMerken(...was.flatMap(({ e }) => e.spuren.map((spur) => ({ spur, kennung: e.kennung }))));
  }

  /** Wartet, bis die Engine den neuen Plan spielt: Erst dann lässt die Vorschau los, und die Fahrt übernimmt ohne Lücke. */
  const planDa = () => new Promise((fertig) => {
    const o = jetztOrt();
    if (!o?.spielt) { fertig(); return; }
    const zeit = setTimeout(() => { warteAufPlan = null; fertig(); }, 1400);
    warteAufPlan = () => { clearTimeout(zeit); warteAufPlan = null; fertig(); };
  });

  function ereignis(e) {
    if (e?.type === 'seqZeitlinie' && e.adresse === 255 && e.spielend) warteAufPlan?.();
  }

  // ── Knopf „Behalten“ ──────────────────────────────────────────────────────────────────────────────────

  const knopf = baue('button', 'fa-behalten');
  knopf.type = 'button';
  knopf.setAttribute('aria-keyshortcuts', 'b');
  knopf.setAttribute('aria-label', 'Letzte Reglerbewegung behalten');
  const spur0 = baue('canvas', 'fa-behalten-spur');
  spur0.setAttribute('aria-hidden', 'true');
  const leerzeichen = baue('i', 'fa-behalten-leer');
  leerzeichen.append(symbol('kurve', 16));
  knopf.append(spur0, leerzeichen, baue('span', '', 'Fahrt behalten'));
  knopf.addEventListener('click', () => oeffnen());
  platz.append(knopf);
  let knopfZeit = 0, knopfStand = '';
  knopfZeigen();

  function knopfZeigen(sofort = false) {
    const liste = platte ? [] : bewegte();
    const an = liste.length > 0;
    const stand = platte ? 'offen' : an ? 'da' : 'leer';
    if (stand !== knopfStand) {
      knopfStand = stand;
      // Der Knopf geht nie weg, er ist nur matt: So springt nichts, und man findet ihn, bevor man ihn braucht.
      knopf.setAttribute('aria-disabled', String(stand === 'leer'));
      knopf.title = { offen: 'Als Fahrt ins Muster schreiben (Eingabe)', da: 'Die letzte Reglerbewegung behalten (B)',
        leer: 'Behalten (B): Dreh bei laufender Musik an einem Regler, dann wird daraus eine Fahrt' }[stand];
      if (stand === 'leer') spur0.getContext('2d')?.clearRect(0, 0, spur0.width, spur0.height);
    }
    if (!an || (!sofort && uhr() - knopfZeit < 60)) return;
    knopfZeit = uhr();
    const r = runde(), e = r ? r.ring.find((x) => x.schluessel === liste[0].schluessel) : liste[0];
    const dichte = Math.min(3, devicePixelRatio || 1), b = 40, h = 18;
    if (spur0.width !== Math.round(b * dichte)) { spur0.width = Math.round(b * dichte); spur0.height = Math.round(h * dichte); }
    const c = spur0.getContext('2d');
    c.setTransform(dichte, 0, 0, dichte, 0, 0);
    c.clearRect(0, 0, b, h);
    const von = r ? r.anfang : Math.min(gruppe?.anfang ?? 0, (gruppe?.letzte ?? 0) - 480), bis = r ? r.ende : (gruppe?.letzte ?? 1) + 60;
    linie(c, e, von, bis, (t) => 3 + (b - 6) * (t - von) / (bis - von), (a) => h - 3 - (h - 6) * a, farbe('--display-signal'), 1.5, 1);
  }

  // ── Farben und Linien ─────────────────────────────────────────────────────────────────────────────────

  /** Displayfarben gelten in beiden Erscheinungsbildern gleich; einmal gelesen genügt. */
  const farbSpeicher = new Map();
  function farbe(name) {
    let f = farbSpeicher.get(name);
    if (!f) { f = getComputedStyle(document.documentElement).getPropertyValue(name).trim() || '#64bbf1'; farbSpeicher.set(name, f); }
    return f;
  }

  /** Zeichnet die Bewegung eines Reglers zwischen `von` und `bis` als feine Linie. */
  function linie(c, e, von, bis, x, y, ton, breite, deckung) {
    const raum = fahrtRaum(e.param), stufig = istStufig(e.param);
    c.save();
    c.globalAlpha = deckung;
    c.strokeStyle = ton; c.lineWidth = breite; c.lineJoin = 'round'; c.lineCap = 'round';
    c.beginPath();
    let a = wertZuAnteil(e.param, wertBei(e.punkte, von, raum, stufig));
    c.moveTo(x(von), y(a));
    for (const q of e.punkte) {
      if (q.t <= von || q.t >= bis) continue;
      const n = wertZuAnteil(e.param, q.w);
      if (stufig) c.lineTo(x(q.t), y(a));
      c.lineTo(x(q.t), y(n));
      a = n;
    }
    c.lineTo(x(bis), y(wertZuAnteil(e.param, wertBei(e.punkte, bis, raum, stufig))));
    c.stroke();
    c.restore();
  }

  // ── Die Leuchtspur ────────────────────────────────────────────────────────────────────────────────────

  function oeffnen() {
    if (platte) { platte.behalten(); return; }
    const p = projekt(), muster = ringMuster;
    if (!p || !muster || !gruppe || !bewegte().length) return;
    const takt = taktVon(p), laenge = laengeVon(p, muster), r = runde();
    if (!(laenge > 0)) return;
    platte = bauePlatte({ muster, takt, laenge, quelle: r?.ring ?? [...ring.values()],
      ...fensterFuer(r?.anfang ?? gruppe.anfang, r ? r.ende - 1 : gruppe.letzte, takt, laenge) });
    knopfZeigen();
    knopf.setAttribute('aria-expanded', 'true');
    bildBestellen();
  }

  function bauePlatte({ muster, takt, laenge, quelle, ende, takte }) {
    const vorherFokus = document.activeElement;
    const ac = new AbortController(), s = { signal: ac.signal };
    const mustertakte = Math.max(1, Math.floor(laenge / takt));
    const wahl = TAKTLAENGEN.filter((n) => n <= mustertakte);
    const alle = bewegte(ende - RING_TAKTE * takt, ende, MERKLICH, quelle);
    const gewaehlt = new Set(bewegte(ende - takte * takt, ende, MERKLICH, quelle).map((e) => e.schluessel));
    let art = mustertakte > 16 ? 'hier' : 'schleife';
    let zu = false, sichert = false;

    const wurzel = baue('section', 'fa-platte');
    wurzel.tabIndex = -1;
    wurzel.setAttribute('role', 'dialog');
    wurzel.setAttribute('aria-label', 'Reglerbewegung behalten');
    const anzeige = baue('div', 'fa-anzeige'), bild = baue('canvas', 'fa-bild'), licht = baue('canvas', 'fa-licht');
    anzeige.append(bild, licht);
    anzeige.setAttribute('aria-hidden', 'true');
    const leiste = baue('div', 'fa-leiste'), chips = baue('div', 'fa-chips');
    const laengen = baue('div', 'fa-laengen');
    laengen.setAttribute('role', 'group'); laengen.setAttribute('aria-label', 'Länge in Takten');
    const laengenKnoepfe = wahl.map((n) => {
      const b = baue('button', 'fa-laenge', String(n));
      b.type = 'button'; b.title = `${takteText(n)} (Taste ${n})`; b.setAttribute('aria-label', takteText(n));
      b.addEventListener('click', () => laengeSetzen(n));
      laengen.append(b);
      return [n, b];
    });
    laengen.append(baue('span', 'fa-einheit', 'Takte'));
    const artKnopf = baue('button', 'fa-art');
    artKnopf.type = 'button';
    artKnopf.addEventListener('click', () => { art = art === 'hier' ? 'schleife' : 'hier'; zeigeWahl(); });
    const satz = baue('p', 'fa-satz'); satz.setAttribute('role', 'status');
    const ja = baue('button', 'fa-ja'), nein = baue('button', 'fa-nein');
    ja.type = nein.type = 'button';
    ja.append(symbol('haken', 14), baue('span', '', 'Behalten'));
    ja.title = 'Als Fahrt ins Muster schreiben (Eingabe)';
    nein.append(symbol('x', 14));
    nein.title = 'Verwerfen (Esc)'; nein.setAttribute('aria-label', 'Verwerfen');
    ja.addEventListener('click', () => { void behalten(); });
    nein.addEventListener('click', () => schliessen());
    leiste.append(chips, satz, laengen, artKnopf, ja, nein);
    wurzel.append(leiste, anzeige);

    const chipJe = new Map();
    for (const e of alle) {
      const c = baue('button', 'fa-chip');
      c.type = 'button';
      const wert = baue('span', 'fa-chip-wert', wertText(e.param, e.punkte.at(-1).w));
      c.title = `${e.geraet} · ${e.param.name}`;
      c.append(baue('span', 'fa-chip-name', alle.length > 2 ? e.param.name : c.title), wert);
      c.disabled = alle.length === 1;
      c.addEventListener('click', () => {
        if (gewaehlt.has(e.schluessel)) { gewaehlt.delete(e.schluessel); loslassen(e.schluessel); } else gewaehlt.add(e.schluessel);
        vorschau(); zeigeWahl();
      });
      chips.append(c);
      chipJe.set(e.schluessel, { c, wert, text: '' });
    }
    karte.append(wurzel);

    const gefuellt = Math.min(RING_TAKTE, Math.max(1, Math.ceil((ende - Math.min(...alle.map((e) => e.punkte[1]?.t ?? ende - 1))) / takt)));
    const sicht = () => Math.max(takte, gefuellt);
    let mass = null;
    const X = (t) => mass.b * (t - (ende - sicht() * takt)) / (sicht() * takt);
    const Y = (a) => mass.u - (mass.u - mass.o) * a;
    const groesse = () => {
      const b = anzeige.clientWidth, h = anzeige.clientHeight, d = Math.min(3, devicePixelRatio || 1);
      mass = { b, h, d, o: 9, u: h - 9 };
      for (const l of [bild, licht]) { l.width = Math.round(b * d); l.height = Math.round(h * d); }
    };

    function zeichne() {
      const c = bild.getContext('2d'), { b, h, d } = mass, ton = farbe('--display-signal');
      c.setTransform(d, 0, 0, d, 0, 0);
      c.clearRect(0, 0, b, h);
      const von = ende - takte * takt, xa = X(von), anfang = ende - sicht() * takt;
      // Schläge kaum, Takte leise.
      const schlaege = sicht() <= 2 ? 4 : 1;
      for (let i = 1; i < sicht() * schlaege; i++) {
        c.fillStyle = i % schlaege === 0 ? 'rgba(226,216,255,.16)' : 'rgba(226,216,255,.06)';
        c.fillRect(Math.round(X(anfang + i * takt / schlaege) * d) / d, 0, 1 / d, h);
      }
      if (xa > 0.5) { c.fillStyle = ton; c.globalAlpha = 0.7; c.fillRect(Math.round(xa * d) / d, 0, 1, h); c.globalAlpha = 1; }
      let erste = true;
      for (const e of alle) {
        const an = gewaehlt.has(e.schluessel);
        if (xa > 0.5) linie(c, e, anfang, von, X, Y, ton, 1.25, an ? 0.35 : 0.15);
        if (!an) { linie(c, e, von, ende, X, Y, ton, 1.25, 0.2); continue; }
        if (erste) {
          const raum = fahrtRaum(e.param), stufig = istStufig(e.param);
          c.beginPath(); c.moveTo(xa, h);
          for (let x = xa; x <= b + 0.5; x += 1.5) c.lineTo(x, Y(wertZuAnteil(e.param, wertBei(e.punkte, von + (ende - von) * (x - xa) / (b - xa), raum, stufig))));
          c.lineTo(b, h); c.closePath();
          c.save(); c.globalAlpha = 0.1; c.fillStyle = ton; c.fill(); c.restore();
        }
        linie(c, e, von, ende, X, Y, ton, 1.75, erste ? 1 : 0.6);
        erste = false;
      }
    }

    /** Je Bild nur der Kopf: eine Linie und je Regler ein Punkt. */
    let kopfDa = false;
    function kopfBild(l) {
      const laeuft = l && l.muster === muster;
      if (!laeuft && !kopfDa) return;
      kopfDa = Boolean(laeuft);
      const c = licht.getContext('2d'), { b, h, d } = mass;
      c.setTransform(d, 0, 0, d, 0, 0);
      c.clearRect(0, 0, b, h);
      if (!laeuft) return;
      const weite = takte * takt, von = ende - weite, t = von + rest(l.abs - von, weite), x = X(t);
      c.fillStyle = farbe('--display-live');
      c.fillRect(x - 0.75, 0, 1.5, h);
      for (const e of alle) {
        if (!gewaehlt.has(e.schluessel)) continue;
        const w = spielt.get(e.schluessel)?.gesendet ?? wertBei(e.punkte, t);
        c.beginPath(); c.arc(x, Y(wertZuAnteil(e.param, w)), 4.5, 0, 7); c.fill();
        const chip = chipJe.get(e.schluessel);
        if (bildNr % 6 === 0) { const text = wertText(e.param, w); if (text !== chip.text) { chip.text = text; chip.wert.textContent = text; } }
      }
    }

    function vorschau() {
      const von = ende - takte * takt, weite = takte * takt;
      for (const e of alle) {
        if (!gewaehlt.has(e.schluessel)) continue;
        const periode = alsPeriode(e.punkte, von, weite, e.param), raum = fahrtRaum(e.param), stufig = istStufig(e.param);
        const da = spielt.get(e.schluessel);
        spielt.set(e.schluessel, { e, muster, griff: da?.griff ?? false, gesendet: da?.gesendet ?? null,
          f: (abs) => wertBei(periode, rest(abs - von, weite), raum, stufig) });
      }
    }
    function zeigeWahl() {
      for (const [n, b] of laengenKnoepfe) b.setAttribute('aria-pressed', String(n === takte));
      for (const [k, { c }] of chipJe) c.setAttribute('aria-pressed', String(gewaehlt.has(k)));
      const ganz = art === 'schleife';
      artKnopf.replaceChildren(symbol(ganz ? 'schleife' : 'kurve', 14), baue('span', '', ganz ? 'Ganzes Muster' : 'Nur hier'));
      artKnopf.title = ganz ? 'Die Bewegung wiederholt sich durch das ganze Muster. Klick: nur dort, wo du gedreht hast.'
        : 'Die Bewegung steht nur dort, wo du gedreht hast. Klick: durch das ganze Muster wiederholen.';
      ja.disabled = gewaehlt.size === 0;
      // Aufgehoben bleibt sie trotzdem.
      const p = projekt();
      const ruht = p && alle.some((e) => gewaehlt.has(e.schluessel) && e.spuren.some((s) => alteFahrt(p, muster, s, e.kennung, e.war[s])?.gilt === false));
      if (!sichert) {
        satz.textContent = gewaehlt.size === 0 ? 'Einen Regler wählen' : ruht ? 'Löst eine ausgeschaltete Fahrt ab' : '';
        satz.title = ruht ? 'Sie bleibt aufgehoben und lässt sich im Reiter „Fahrten“ zurückholen' : '';
        satz.dataset.art = gewaehlt.size === 0 ? '' : 'hinweis';
      }
      zeichne();
    }
    function laengeSetzen(n) {
      if (n === takte || !wahl.includes(n)) return;
      takte = n;
      vorschau(); zeigeWahl();
    }
    const schritt = (r) => laengeSetzen(wahl[Math.min(wahl.length - 1, Math.max(0, wahl.indexOf(takte) + r))]);

    function schliessen({ fokus = true } = {}) {
      if (zu) return;
      zu = true;
      ac.abort();
      for (const e of alle) if (spielt.has(e.schluessel) && !schleifen.has(e.schluessel)) loslassen(e.schluessel);
      platte = null;
      knopf.removeAttribute('aria-expanded');
      const weg = () => wurzel.remove();
      if (wenigerBewegung()) weg();
      else wurzel.animate([{ opacity: 1, transform: 'none' }, { opacity: 0, transform: 'translateY(4px)' }], { duration: 160, easing: 'ease-in', fill: 'forwards' }).finished.then(weg, weg);
      if (fokus) (vorherFokus?.isConnected ? vorherFokus : knopf).focus?.({ preventScroll: true });
      knopfZeigen(true);
      setTimeout(lichterZeichnen, 0);
    }

    async function behalten() {
      if (sichert || zu || !gewaehlt.size) return;
      sichert = true; ja.disabled = true; satz.textContent = '';
      const von = ende - takte * takt, weite = takte * takt;
      const was = alle.filter((e) => gewaehlt.has(e.schluessel)).map((e) => {
        if (art === 'schleife') return { e, periode: alsPeriode(e.punkte, von, weite, e.param), weite, versatz: schleifenVersatz(ende, weite, laenge), art, schleife: true };
        const { von: ab, ...stueck } = griffStueck(e.punkte, von, ende, e.param);
        return { e, ...stueck, versatz: rest(ab, laenge), art };
      });
      try {
        const plan = planDa();
        await schreibe(muster, was);
        await plan;
        // Behalten ist behalten: Der Ring beginnt neu.
        ring.clear(); gruppe = null;
        wurzel.dataset.behalten = 'true';
        schliessen();
      } catch (fehler) {
        sichert = false; ja.disabled = false;
        satz.dataset.art = '';
        satz.textContent = satz.title = `Nicht behalten: ${fehler?.message ?? fehler}`;
      }
    }

    // ── Ort: immer am Knopf, auf der Naht über den Rackzeilen, nie über den Reglern.
    function platzieren() {
      const feld = karte.getBoundingClientRect(), b = Math.min(alle.length > 1 ? 800 : 680, feld.width - 48), h = 124;
      const k = knopf.getBoundingClientRect(), naht = (platz.closest?.('.seq-naht') ?? platz).getBoundingClientRect();
      const x = Math.min(feld.right - 12 - b, Math.max(feld.left + 12, k.right - b));
      const y = !(k.width > 0) ? Math.min(innerHeight, feld.bottom) - h - 14 : naht.top - h - 6 >= feld.top + 44 ? naht.top - h - 6 : naht.bottom + 6;
      Object.assign(wurzel.style, { left: `${Math.round(x)}px`, top: `${Math.round(y)}px`, width: `${Math.round(b)}px`, height: `${h}px` });
    }

    // Rad und Tasten gehören der Leuchtspur, solange sie offen ist; Leertaste, Strg-Griffe und Textfelder nicht.
    let radRest = 0;
    window.addEventListener('wheel', (ev) => {
      if (ev.ctrlKey || imDialog(ev.target)) return;
      ev.preventDefault(); ev.stopPropagation();
      radRest += ev.deltaMode === 1 ? ev.deltaY * 33 : ev.deltaY;
      if (Math.abs(radRest) < 60) return;
      schritt(radRest < 0 ? 1 : -1); radRest = 0;
    }, { ...s, capture: true, passive: false });
    window.addEventListener('keydown', (ev) => {
      if (ev.ctrlKey || ev.altKey || ev.metaKey || istTextfeld(ev) || imDialog(ev.target)) return;
      const tat = { Escape: () => schliessen(), b: () => behalten(), B: () => behalten(), ArrowLeft: () => schritt(1), ArrowUp: () => schritt(1),
        ArrowRight: () => schritt(-1), ArrowDown: () => schritt(-1) }[ev.key]
        ?? (ev.key === 'Enter' && !(ev.target.closest?.('.fa-platte') && ev.target.matches('button:not(.fa-ja)')) ? () => behalten() : null)
        ?? (/^[1-9]$/.test(ev.key) ? () => laengeSetzen(Number(ev.key)) : null);
      if (!tat) return;
      ev.preventDefault(); ev.stopImmediatePropagation();
      if (!ev.repeat) void tat();
    }, { ...s, capture: true });
    addEventListener('resize', () => { platzieren(); groesse(); zeichne(); }, s);
    // Ein Klick auf einen Takt im Bild wählt die Länge bis dorthin.
    bild.addEventListener('pointerdown', (ev) => {
      const r = bild.getBoundingClientRect(), t = (1 - (ev.clientX - r.left) / r.width) * sicht();
      laengeSetzen(wahl.find((n) => n >= t) ?? wahl.at(-1));
    }, s);

    platzieren(); groesse(); vorschau(); zeigeWahl();
    if (!wenigerBewegung()) wurzel.animate([{ opacity: 0, transform: 'translateY(6px)' }, { opacity: 1, transform: 'none' }], { duration: 140, easing: 'ease-out' });
    wurzel.focus({ preventScroll: true });
    return {
      muster, behalten: () => void behalten(), schliessen, bild: kopfBild,
      weglassen(k) { if (gewaehlt.delete(k)) zeigeWahl(); },
    };
  }

  // ── Fahrtschleife ─────────────────────────────────────────────────────────────────────────────────────

  let zug = null;
  addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || !karte.contains(e.target)) { zug = null; return; }
    const l = stelle();
    zug = l ? { abs: l.abs, umschalt: e.shiftKey } : null;
  }, true);
  // In der Blasenphase nach dem Loslassen des Knopfs: Sein letzter Wert liegt dann schon im Ring.
  addEventListener('pointerup', (e) => {
    const z = zug; zug = null;
    if (!z || !e.shiftKey || platte) return;
    const { clientX: x, clientY: y } = e;
    setTimeout(() => schleifeBeginnen(z, x, y), 0);
  });
  addEventListener('pointercancel', () => { zug = null; }, true);

  function schleifeBeginnen(z, x, y) {
    const p = projekt(), l = stelle(p);
    if (!p || !l || ringMuster !== l.muster) return;
    const ppq = ppqVon(p), laenge = laengeVon(p, l.muster);
    // Umschalt schon beim Anfassen heißt Feinstellen; erst ein Hin und Her ist dann eine Bewegung.
    const liste = bewegte(z.abs - 1, Infinity, SCHLEIFE_AB).filter((e) => !z.umschalt || kehrtUm(e, z.abs));
    if (!liste.length) return;
    // Lief die Bewegung über das Ende eines Kreises, zählt die gespielte Zeit.
    const echt = (punkte) => (l.kreis ? ohneLuecken(punkte, l.abs, l.kreis, laenge) : punkte), griffAb = echt([{ t: z.abs }])[0].t;
    for (const roh of liste) {
      const e = l.kreis ? { ...roh, punkte: echt(roh.punkte) } : roh;
      const teil = e.punkte.filter((q) => q.t >= griffAb - 1);
      const von = teil[0].t, bis = teil.at(-1).t;
      if (bis - von < ppq / 2) continue;
      const schlaege = schlaegeRasten(bis - von, ppq, Math.floor(laenge / ppq));
      const weite = schlaege * ppq;
      const periode = alsPeriode(e.punkte, von, bis - von, e.param, Math.min(120, (bis - von) / 16));
      schleifen.set(e.schluessel, { e: { ...e, punkte: e.punkte.slice() }, periode: strecken(periode, bis - von, weite), weite,
        start: Math.round(l.abs / (ppq / 4)) * (ppq / 4), muster: l.muster });
      schleifeSpielen(e.schluessel);
      ring.delete(e.schluessel);
    }
    if (!schleifen.size) return;
    if (!ring.size) gruppe = null;
    knopfZeigen(true);
    schreibenBald();
    lichterZeichnen();
    blaseZeigen(liste[0].schluessel, { x, y });
    bildBestellen();
  }

  /** Wechselte der Regler seit `ab` merklich die Richtung? */
  function kehrtUm(e, ab) {
    let hoch = -1, tief = 2, auf = false, abwaerts = false;
    for (const q of e.punkte) {
      if (q.t < ab) continue;
      const a = wertZuAnteil(e.param, q.w);
      hoch = Math.max(hoch, a); tief = Math.min(tief, a);
      if (a - tief > 0.03) { auf = true; if (abwaerts) return true; hoch = a; }
      if (hoch - a > 0.03) { abwaerts = true; if (auf) return true; tief = a; }
    }
    return false;
  }

  function schleifeSpielen(schluessel) {
    const s = schleifen.get(schluessel);
    if (!s) return;
    const { param } = s.e, raum = fahrtRaum(param), stufig = istStufig(param), da = spielt.get(schluessel);
    spielt.set(schluessel, { e: s.e, muster: s.muster, griff: da?.griff ?? false, gesendet: da?.gesendet ?? null, gezeigt: da?.gezeigt ?? null, imTakt: !!s.bewegung,
      f: s.bewegung ? (abs) => bewegungWert(param, s.bewegung, abs - s.start) : (abs) => wertBei(s.periode, rest(abs - s.start, s.weite), raum, stufig) });
  }

  function schreibenBald(ms = RUHE_MS) {
    clearTimeout(schreibZeit);
    schreibZeit = setTimeout(schleifenSchreiben, ms);
  }
  /** Das Versprechen, solange eine Schleife gerade ins Projekt geht. */
  let schreibt = null;
  function schleifenSchreiben() {
    const dies = schleifenSichern().finally(() => { if (schreibt === dies) schreibt = null; });
    return schreibt = dies;
  }
  /** Geht sie eben ins Projekt, wartet der Schritt darauf und nimmt sie dann dort zurück. */
  function letzteFreieBeenden() {
    if (schreibt) return schreibt;
    const schluessel = [...schleifen.keys()].at(-1);
    if (!schluessel) return null;
    clearTimeout(schreibZeit);
    void schleifeBeenden(schluessel).then(() => { if (schleifen.size) schreibenBald(); });
    return true;
  }

  async function schleifenSichern() {
    const wartet = (s) => !s.fehler && !s.unterwegs, muster = [...schleifen.values()].find(wartet)?.muster;
    const stueck = [...schleifen].filter(([, s]) => s.muster === muster && wartet(s));
    if (!stueck.length) return;
    // Wer das Menü schließt, während sie schon hinausgeht, schreibt sie nicht noch einmal.
    for (const [, s] of stueck) s.unterwegs = true;
    const laenge = laengeVon(projekt(), muster);
    try {
      const plan = planDa();
      await schreibe(muster, stueck.map(([, s]) => ({ e: s.e, ...(s.bewegung ? bewegungPeriode(s.e.param, s.bewegung) : { periode: s.periode, weite: s.weite }),
        versatz: rest(s.start, laenge), art: 'schleife', schleife: true })));
      for (const [, { e, bewegung }] of stueck) if (bewegung) for (const { bahn } of schleifenAm(projekt(), muster, e.spuren, e.kennung)) geschrieben.set(bahn.id, bewegung);
      await plan;
      // Zwei Züge kurz nacheinander: Der erste Plan kann noch der des ersten sein. Losgelassen wird, sobald die Engine diese Fassung spielt.
      for (let i = 0; i < 20 && jetztOrt()?.spielt && editor.spieltFassung?.() === false; i++) await new Promise((f) => setTimeout(f, 50));
      for (const [k, s] of stueck) if (schleifen.get(k) === s) { schleifen.delete(k); uebergeben(k); }
    } catch (fehler) {
      // Sie läuft weiter, nur eben nicht im Projekt; eine andere Länge versucht es neu.
      for (const [k, s] of stueck) if (schleifen.get(k) === s) Object.assign(s, { unterwegs: false, fehler: `Läuft, aber nicht gesichert: ${fehler?.message ?? fehler}` });
      blaseZeigen(stueck[0][0]);
    }
    lichterZeichnen();
    schleifenMelden();
    if ([...schleifen.values()].some((s) => !s.fehler && !s.unterwegs)) schreibenBald();
  }

  // Ein Regler heißt nach seiner ersten Stimme (`data-fahrt-ziel`); stellt er mehrere, nennt `data-fahrt-stimmen` alle.
  const stimmenAn = (spalte, schluessel) => spalte?.dataset.fahrtStimmen?.split('|') ?? [schluessel.slice(0, schluessel.indexOf('|'))];
  const kennungVon = (schluessel) => schluessel.slice(schluessel.indexOf('|') + 1);
  /** Die Schleifen an diesen Stimmen, die noch nicht im Projekt stehen: `[Schlüssel, Schleife]`. */
  const freie = (spuren, kennung) => [...schleifen].filter(([, s]) => s.e.kennung === kennung && s.e.spuren.some((x) => spuren.includes(x)));

  /** Die Schleife eines Reglers, gleich ob sie noch frei läuft oder schon als Fahrt im Muster steht. */
  function schleifeVon(schluessel, spalte = zielEl(schluessel)) {
    const spuren = stimmenAn(spalte, schluessel), kennung = kennungVon(schluessel);
    const [frei] = freie(spuren, kennung).map(([, s]) => s);
    if (frei) return { weite: frei.weite, start: frei.start, muster: frei.muster, fehler: frei.fehler, spuren, kennung };
    const p = projekt(), o = jetztOrt(), muster = (o?.spielt && o.klingt) || o?.musterId;
    if (!p?.extensions?.fahrtschleifen || !muster) return null;
    const [da] = schleifenAm(p, muster, spuren, kennung);
    return da ? { weite: da.weite, start: 0, muster, spuren, kennung } : null;
  }

  /** Jede Stimme des Reglers, deren Schleife so lang ist wie die gezeigte, bekommt die neue Länge. */
  function laengeAendern(schluessel, ticks) {
    const p = projekt(), da = schleifeVon(schluessel);
    if (!p || !da || !(ticks > 0) || ticks > laengeVon(p, da.muster)) return false;
    if (ticks === da.weite) return true;
    // Was schon als Fahrt im Muster steht, kommt zurück in die Hand der Oberfläche; es läuft dort weiter, bis das Neue steht.
    // Eine erkannte Form wird für die neue Länge gerechnet, eine von Hand gedrehte Bewegung gestreckt.
    const lose = freie(da.spuren, da.kennung).flatMap(([, s]) => s.e.spuren);
    const fest = schleifenAm(p, da.muster, da.spuren.filter((x) => !lose.includes(x)), da.kennung).filter((x) => x.weite === da.weite);
    for (const b of fest.length ? alsBewegungen(fest, beschreibe(p, fest[0].spur, da.kennung, da.muster)?.param) : []) {
      const [spur] = b.spuren, k = `${spur}|${da.kennung}`, was = beschreibe(p, spur, da.kennung, da.muster), sicht = musterSicht(p, da.muster);
      if (!was) return false;
      const grund = Object.fromEntries(b.spuren.map((x) => [x, spurWert(sicht, x, da.kennung)]));
      schleifen.set(k, { e: { schluessel: k, spur, spuren: b.spuren, kennung: da.kennung, ...was, punkte: [], vor: grund[spur], war: b.war, grund },
        periode: b.periode, bewegung: formVon(b, was.param), weite: b.weite, start: 0, muster: da.muster });
    }
    for (const [k, s] of freie(da.spuren, da.kennung)) {
      if (s.weite !== da.weite) continue;
      const neu = s.bewegung ? { bewegung: { ...s.bewegung, weite: ticks, teile: undefined } } : { periode: strecken(s.periode, s.weite, ticks) };
      schleifen.set(k, { ...s, ...neu, fehler: null, unterwegs: false, weite: ticks, start: Math.floor(s.start / ticks) * ticks });
      schleifeSpielen(k);
    }
    schreibenBald();
    lichterZeichnen();
    bildBestellen();
    return true;
  }

  /** Beendet die gezeigte Schleife an allen Stimmen des Reglers. */
  async function schleifeBeenden(schluessel) {
    const da = schleifeVon(schluessel);
    if (da) await beende(schluessel, da, (s) => s.weite === da.weite);
  }
  /** Beendet im Muster `muster` die Schleifen dieser Stimmen, die `trifft` nennt, freie wie gesicherte. */
  async function beende(schluessel, { muster, spuren, kennung }, trifft = () => true) {
    let nicht = '';
    blaseSchliessen();
    const p = projekt(), lose = freie(spuren, kennung).filter(([, s]) => s.muster === muster && trifft(s));
    const fest = p ? schleifenAm(p, muster, spuren, kennung).filter(trifft).map((x) => x.bahn.id) : [];
    for (const [k] of lose) schleifen.delete(k);
    lichterZeichnen();
    try {
      const rumpf = p && schleifenBeenden(p, muster, fest, fahrtKennung, lose.flatMap(([, s]) => s.e.spuren.map((x) => s.e.war[x]).filter(Boolean)));
      if (rumpf) { const plan = planDa(); await fahrtTat(rumpf); await plan; }
      for (const [k] of lose) if (!schleifen.has(k)) loslassen(k);
    } catch (fehler) {
      for (const [k, s] of lose) if (spielt.has(k) && !schleifen.has(k)) schleifen.set(k, s);
      schreibenBald();
      nicht = `Nicht beendet: ${fehler?.message ?? fehler}`;
      blaseZeigen(schluessel);
      blaseSatz(nicht);
    }
    lichterZeichnen();
    schleifenMelden();
    return nicht;
  }

  // ── Im Takt schwingen

  const schleifenMelden = () => { for (const fn of [...schleifenHoerer]) fn(); };

  /**
   * Was das Menü am Regler `ziel` mit einer Bewegung im Takt tun kann; `null`, wenn er nie fährt. `spuren`: alle Stimmen, die er stellt.
   * Die Bewegung gehört dem Muster, das man bearbeitet; klingt ein anderes, ist sie erst dort zu hören.
   */
  function bewegen(ziel, spuren = stimmenAn(zielEl(ziel), ziel)) {
    const p0 = projekt(), muster = jetztOrt()?.musterId ?? null, kennung = kennungVon(ziel);
    const was = p0 && laengeVon(p0, muster) > 0 ? beschreibe(p0, spuren[0], kennung, muster) : null;
    if (!was) return null;
    const { param } = was, wo = { muster, spuren, kennung }, hier = () => freie(spuren, kennung).filter(([, s]) => s.muster === muster);
    /** Eine freie Schleife gibt beides weiter. */
    function neuerGriff(vor, frei) {
      const p = projekt(), sicht = musterSicht(p, muster), je = (hol) => Object.fromEntries(spuren.map((spur) => [spur, hol(spur)]));
      const erbe = (feld, spur) => frei.find(([, s]) => s.e.spuren.includes(spur))?.[1].e[feld]?.[spur];
      return { schluessel: ziel, spur: spuren[0], spuren, kennung, ...was, punkte: [], vor,
        war: je((spur) => erbe('war', spur) ?? bahnenImMuster(p, [spur], kennung, muster)[0] ?? null), grund: je((spur) => erbe('grund', spur) ?? spurWert(sicht, spur, kennung)) };
    }
    const griff = {
      param,
      laenge: () => laengeVon(projekt(), muster),
      /**
       * `ruhe`: der gespeicherte Wert. `bewegung`: die Form, die hier schwingt, oder `null`; fährt eine Schleife von Hand, nennt sie
       * `periode` und `weite`. `fehler`: warum sie nicht im Projekt steht.
       */
      stand() {
        const p = projekt(), o = jetztOrt(), [frei] = hier().map(([, s]) => s), ruhe = spurWert(musterSicht(p, muster), spuren[0], kennung) ?? param.vorgabe;
        const [b] = frei ? [frei] : alsBewegungen(schleifenAm(p, muster, spuren, kennung).slice(0, 1), param);
        return { ruhe, bewegung: b ? formVon(b, param) : null, periode: b?.periode ?? null, weite: b?.weite ?? null, fehler: frei?.fehler ?? null,
          stueck: kettenfahrtFuehrt(p, spuren, kennung, editor.kettenLage?.()), woanders: !!o?.spielt && !!o.klingt && o.klingt !== muster };
      },
      /** Ab jetzt schwingt er so. Geschrieben wird erst mit `fertig`. */
      setze(bewegung) {
        const frei = hier(), e = frei.length === 1 && frei[0][0] === ziel ? frei[0][1].e : neuerGriff(bewegung.b, frei);
        for (const [k] of frei) if (k !== ziel) { schleifen.delete(k); loslassen(k); }
        clearTimeout(schreibZeit);
        schleifen.set(ziel, { e, bewegung, weite: bewegung.weite, start: 0, muster });
        schleifeSpielen(ziel);
        bildBestellen();
      },
      /** Schreibt sie nach `ms`. Ohne Wartezeit steht sie noch in diesem Aufruf in der Sicht: Wer danach die Fahrt öffnet, findet sie. */
      fertig(ms = 0) {
        if (!hier().some(([, s]) => !s.unterwegs)) return;
        clearTimeout(schreibZeit);
        if (ms > 0) schreibenBald(ms); else void schleifenSchreiben();
        lichterZeichnen();
      },
      verwirf() {
        for (const [k] of hier()) { schleifen.delete(k); loslassen(k); }
        lichterZeichnen(); schleifenMelden();
      },
      async aus() { const nicht = await beende(ziel, wo); if (nicht) throw Error(nicht); },
      /** Die gehörte Stelle in diesem Muster in Ticks; `null`, wenn es nicht klingt. */
      stelle() { const o = jetztOrt(); return o?.spielt && o.klingt === muster && Number.isFinite(o.klingtTick) ? o.klingtTick : null; },
      /** Wann diese Spuren im Muster anschlagen, in Ticks. */
      anschlaege: () => (musterVon(projekt(), muster)?.notes ?? []).filter((n) => spuren.includes(n.trackId)).map((n) => n.start.tick),
      /** Die anderen Muster des Stücks, in denen etwas steht: `[{ id, nr, sperre, fahrt }]`; `sperre` sagt, warum die Bewegung `b` dort nicht
       * passt, `fahrt`, dass dort eine Fahrt läuft, die keine Schleife ist: Die käme weg, und in diesem Muster sieht man es nicht. */
      andere(b = griff.stand().bewegung) {
        const p = projekt(), ids = p?.globalSequencer?.state?.patternIds ?? [], { laengen } = vermerke(p);
        return !b || !ids.includes(muster) ? [] : ids.map((id, i) => ({ id, nr: i + 1, m: musterVon(p, id) })).filter(({ id, m }) => id !== muster && m?.notes?.length > 0)
          .map(({ id, nr, m }) => ({ id, nr, sperre: laengeSperre(b.form, b.weite, m.length.tick, { param, b: b.b, z: b.z }), fahrt: bahnenImMuster(p, spuren, kennung, id).some((bahn) => !laengen[bahn]) }));
      },
      /** Dieselbe Bewegung in jedem anderen Muster, in das sie passt: ein Schritt. Gibt zurück, was `andere` nannte. */
      async inAlle() {
        await schreibt;
        if (hier().length) { clearTimeout(schreibZeit); await schleifenSchreiben(); }
        const { bewegung } = griff.stand(), alle = griff.andere(bewegung), passt = alle.filter((m) => !m.sperre);
        if (!passt.length) return alle;
        const teil = bewegungPeriode(param, bewegung), ids = passt.map(() => spuren.map(() => fahrtKennung()));
        const lokal = (p) => passt.reduce((q, { id }, i) => {
          if (!musterVon(q, id)) return q;
          let n = 0;
          return fahrtLokal(bewegungenEinsetzen(q, id, [{ e: { spuren, kennung, param }, ...teil, versatz: 0, art: 'schleife', schleife: true }], () => ids[i][n++], grenzeJetzt))(q);
        }, p);
        // Was nicht geht (32 Fahrten je Muster), sagt sich hier, bevor es in der Schlange steht.
        lokal(projekt());
        await schreibweg.dokument(lokal);
        for (const id of ids.flat()) geschrieben.set(id, bewegung);
        return alle;
      },
      /** Hört auf jede Änderung daran, auch auf Zurück; gibt die Abmeldung. Ab jetzt stehen Länge und Ende im Menü: Die Blase am Regler geht. */
      abonniere(fn) {
        blaseSchliessen(); unterZeiger = null;
        schleifenHoerer.add(fn);
        const ab = schreibweg.abonniere(() => fn());
        return () => { schleifenHoerer.delete(fn); ab?.(); };
      },
    };
    return griff;
  }

  // ── Lichtpunkt am Regler ──────────────────────────────────────────────────────────────────────────────

  const lichter = new Map();   // Element der Spalte → { el, lauf, marke }
  function lichterZeichnen() {
    const p = projekt(), o = jetztOrt();
    const noetig = schleifen.size > 0 || p?.extensions?.fahrtschleifen;
    if (!noetig && !lichter.size) return;
    const gesehen = new Set();
    if (noetig) for (const spalte of karte.querySelectorAll('[data-fahrt-ziel]')) {
      const s = schleifeVon(spalte.dataset.fahrtZiel, spalte);
      const dreh = s && spalte.querySelector('.dreh');
      if (!dreh) continue;
      gesehen.add(spalte);
      let l = lichter.get(spalte);
      if (!l) {
        l = { el: baue('span', 'fa-kreis'), lauf: null, marke: '' };
        l.el.setAttribute('aria-hidden', 'true');
        l.el.append(baue('i'));
        dreh.append(l.el);
        lichter.set(spalte, l);
      }
      const laeuft = Boolean(o?.spielt && o.klingt === s.muster);
      const marke = `${s.weite}|${s.start}|${laeuft}`;
      if (l.marke === marke) continue;
      l.marke = marke;
      l.lauf?.cancel(); l.lauf = null;
      if (laeuft && !wenigerBewegung()) {
        // Schneller als ein Schlag je Umlauf flackerte der Punkt nur; dann steht er für den Schlag.
        const weite = Math.max(s.weite, ppqVon(p)), stell = lage?.muster === s.muster ? lage.abs : o.klingtTick ?? 0;
        l.lauf = l.el.animate([{ transform: 'rotate(0turn)' }, { transform: 'rotate(1turn)' }], { duration: weite / tempoVon(p), iterations: Infinity });
        l.lauf.currentTime = rest(stell - s.start, weite) / tempoVon(p);
      }
    }
    for (const [spalte, l] of lichter) if (!gesehen.has(spalte) || !spalte.isConnected) { l.lauf?.cancel(); l.el.remove(); lichter.delete(spalte); }
  }

  // ── Blase am Regler: Länge und Ende einer Schleife. Ist das Menü am Regler offen, stehen sie dort, und es gibt keine Blase ───────────

  let blase = null, unterZeiger = null, blasenZeit = 0;
  function blaseSchliessen() { clearTimeout(blasenZeit); blase?.el.remove(); blase = null; }
  function blaseSatz(text) { if (blase) { blase.satz.textContent = text; } }
  const zielEl = (schluessel) => karte.querySelector(`[data-fahrt-ziel="${CSS.escape(schluessel)}"]`);

  function blaseZeigen(schluessel, ersatz = null) {
    const s = schleifenHoerer.size ? null : schleifeVon(schluessel);
    if (!s) return;
    if (blase?.schluessel !== schluessel) {
      blaseSchliessen();
      const el = baue('div', 'fa-blase');
      el.setAttribute('role', 'group'); el.setAttribute('aria-label', 'Fahrtschleife');
      const kurz = baue('button'), lang = baue('button'), weg = baue('button'), text = baue('span', 'fa-blase-laenge'), satz = baue('span', 'fa-blase-satz');
      for (const [b, zeichen, name, tat] of [[kurz, '−', 'Schleife halb so lang', () => stufe(-1)], [lang, '+', 'Schleife doppelt so lang', () => stufe(1)]]) {
        b.type = 'button'; b.textContent = zeichen; b.title = name; b.setAttribute('aria-label', name); b.addEventListener('click', tat);
      }
      weg.type = 'button'; weg.title = 'Schleife beenden: Die Fahrt davor läuft wieder'; weg.setAttribute('aria-label', 'Schleife beenden'); weg.append(symbol('halt', 12));
      weg.addEventListener('click', () => { void schleifeBeenden(schluessel); });
      const stufe = (r) => { const d = schleifeVon(schluessel); if (d) laengeAendern(schluessel, r > 0 ? d.weite * 2 : Math.max(ppqVon(projekt()) / 4, Math.round(d.weite / 2))); blaseZeigen(schluessel); };
      text.title = 'Tasten 1 bis 8 über dem Regler: Takte, mit Umschalt: Schläge';
      el.append(kurz, text, lang, weg, satz);
      el.addEventListener('pointerenter', () => { clearTimeout(blasenZeit); unterZeiger = schluessel; });
      el.addEventListener('pointerleave', () => { unterZeiger = null; blaseBald(); });
      document.body.append(el);
      blase = { el, text, satz, schluessel };
      const r = (zielEl(schluessel)?.querySelector('.dreh') ?? zielEl(schluessel))?.getBoundingClientRect()
        ?? { left: ersatz?.x ?? innerWidth / 2, right: ersatz?.x ?? innerWidth / 2, bottom: (ersatz?.y ?? 200) + 14, top: ersatz?.y ?? 200 };
      const b = el.getBoundingClientRect();
      const unten = r.bottom + 46 + b.height < innerHeight;
      Object.assign(el.style, { left: `${Math.round(Math.min(innerWidth - b.width - 8, Math.max(8, (r.left + r.right) / 2 - b.width / 2)))}px`,
        top: `${Math.round(unten ? r.bottom + 44 : r.top - b.height - 10)}px` });
    }
    blase.text.textContent = laengeText(s.weite, ppqVon(projekt()));
    blase.satz.textContent = s.fehler ?? '';
    blaseBald(s.fehler ? 6000 : 2600);
  }
  function blaseBald(ms = 700) { clearTimeout(blasenZeit); blasenZeit = setTimeout(() => { if (blase && unterZeiger === blase.schluessel) blaseBald(); else blaseSchliessen(); }, ms); }

  karte.addEventListener('pointerover', (e) => {
    const spalte = e.target.closest?.('[data-fahrt-ziel]');
    unterZeiger = spalte && lichter.has(spalte) ? spalte.dataset.fahrtZiel : null;
    if (unterZeiger && !e.buttons && blase?.schluessel !== unterZeiger) blaseZeigen(unterZeiger);
  });

  // ── Tasten ────────────────────────────────────────────────────────────────────────────────────────────

  window.addEventListener('keydown', (e) => {
    if (platte || e.ctrlKey || e.altKey || e.metaKey || istTextfeld(e) || imDialog(e.target) || !karte.isConnected || karte.getClientRects().length === 0) return;
    // `code`, weil Umschalt aus der Ziffer ein Zeichen macht.
    const ziffer = /^(?:Digit|Numpad)([1-8])$/.exec(e.code)?.[1];
    const regler = schleifenHoerer.size ? null : unterZeiger ?? blase?.schluessel;
    if (ziffer && regler && schleifeVon(regler)) {
      e.preventDefault(); e.stopImmediatePropagation();
      const ppq = ppqVon(projekt());
      let satzDanach = '';
      if (!laengeAendern(regler, Number(ziffer) * (e.shiftKey ? ppq : 4 * ppq))) satzDanach = 'So lang ist dieses Muster nicht';
      blaseZeigen(regler);
      blaseSatz(satzDanach);
      return;
    }
    // In den Noten heißt B „Gleiten“, solange dort Töne gewählt sind; dieser Fänger sitzt davor und lässt sie durch.
    const toene = Number(e.target?.closest?.('.seq-freies-raster')?.dataset.auswahl) > 0;
    if (e.key.toLowerCase() === 'b' && !toene && !e.shiftKey && !e.repeat && !knopf.hidden) { e.preventDefault(); e.stopImmediatePropagation(); oeffnen(); }
  }, true);

  // ── Bild ──────────────────────────────────────────────────────────────────────────────────────────────

  function bildBestellen() { if (!bildWunsch) bildWunsch = requestAnimationFrame(bild); }
  let zuletztLichter = 0;
  function bild() {
    bildWunsch = 0; bildNr++;
    const p = projekt();
    const l = stelle(p);
    if (p) spieleBild(l, p);
    platte?.bild(l);
    if (uhr() - zuletztLichter > 400) { zuletztLichter = uhr(); lichterZeichnen(); }
    // Weiter nur, solange etwas läuft: eine Vorschau, eine freie Schleife oder ein Ring, dessen Zeit weiterzählt.
    if (platte || spielt.size || (l && ring.size)) bildBestellen();
  }
  // Kreisende Lichter brauchen kein eigenes Bild; sie folgen Wechseln von Ort, Lauf und Projekt.
  ort.abonniere(() => { if (lichter.size || schleifen.size || projekt()?.extensions?.fahrtschleifen) { if (uhr() - zuletztLichter > 400) { zuletztLichter = uhr(); lichterZeichnen(); } } if (platte || spielt.size) bildBestellen(); });
  schreibweg.abonniere(() => {
    if (platte && !musterVon(projekt(), platte.muster)) platte.schliessen({ fokus: false });
    lichterZeichnen();
  });

  editor.vorZurueck?.({ da: () => schleifen.size > 0, tat: letzteFreieBeenden });
  return {
    gesendet, ereignis, bewegen,
    /** Nach einem Verbindungsende hat die Engine alle Griffe losgelassen. */
    verbindungReset() {
      clearTimeout(schreibZeit);
      for (const s of spielt.values()) s.griff = false;
      for (const k of [...schleifen.keys()]) { schleifen.delete(k); loslassen(k); }
      platte?.schliessen({ fokus: false });
      lage = null;
      warteAufPlan?.();
      grenzeJetzt = PUNKTE_MAX;
    },
    /** Für Agentensicht und Proben. */
    stand: () => ({ belegt: !knopf.hidden, offen: Boolean(platte), spielt: [...spielt.keys()], schleifen: [...schleifen.keys()] }),
  };
}
