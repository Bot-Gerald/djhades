/**
 * Von links nach rechts wie das Signal: die Spur, ihre Effekte als Module, der Platz zum Einsetzen, der Ausgang mit
 * lebendem Spektrum und Stereobild. Jedes Modul zeigt ein Bild seiner Einstellung, und das Bild ist selbst ein Griff:
 * waagerecht der eine, senkrecht der andere Wert. Ein Modul wandert, wenn man es am Kopf zieht.
 */
import { BAENDER, abonniere } from './abgriff.js';
import { spektrum, stereobild } from './abgriff-bild.js';
import { ruesteDrehregler } from './drehregler.js';
import { lageEffekt, saubereLage } from './verzerrer-lage.js';
import { bpmVon } from './seq-mixer-modell.js';
import { VERGLEICH, fxAus, fxKennung, fxParam } from './effekt-fahrt.js';
import { fahrtBahn, fahrtWertBei } from './geraet-fahrtwert.js';
import { fingerabdruck, formatiere } from './geraet-katalog.js';
import { vorschauAn } from './geraet-regler.js';
import { istGehalten, liveZug } from './live-zug.js';
import { erstelleRadweg, stelltMitRad } from './rad-regel.js';
import { FX_BILD, effektName, effektParameter, effektRezepte } from './schnitt-fx-modell.js';
import { dockReiterAnmelden } from './seq-dock-register.js';
import { HZ_BIS, HZ_VON, hzAnteil } from './effekt-zeichnen.js';
import { effektBild, eingangsSpitze, inViertelDb, neuerOrt } from './seq-effektkette-bilder.js';
import { pegelBild } from './seq-mixer-bilder.js';
import { STIMMFARBEN, geraetFarbeVon, notenFarbe } from './seq-geraete-rack.js';
import { spurSymbol } from './seq-schrittraster.js';
import { ausDemStueck, tonwahl } from './seq-effekt-tonart.js';
import { hallend, klangtreu } from './effekt-klang.js';
import { wegBild, wegSkala, wegspeicher, wegzeit } from './effekt-weg.js';
import { baueEffektwahl } from './seq-effektwahl.js';
import { spurenVon } from './seq-mixer-modell.js';
import { neueId } from './protocol.js';
import { mitSpureffekten, spureffekt, spurWerte } from './spureffekte.js';
import { baueVokalFolge } from './vokal-folge.js';
import { symbol } from './symbole.js';
import { TOR_VORLAGEN, alle32, schrittKode, vorlageAnwenden } from './takttor-modell.js';
import { FEIN } from './rad-regel.js';

const ARTEN = mitSpureffekten(['filter', 'distortionChain', 'saturation', 'compressor', 'movement', 'gate', 'echo', 'hall']);
export const HOECHSTENS = 8;
/** Je Art: die Knöpfe mit gedrucktem Wort, wie viele in einer Zeile stehen, die Breite des Moduls, die zwei Werte des Bildes. */
const TAFEL = Object.freeze({
  filter: {breite: 204, spalten: 3, bild: ['cutoffHz', 'resonanceQ'], knoepfe: [['cutoffHz', 'Frequenz'], ['resonanceQ', 'Resonanz'], ['mix', 'Mix']]},
  distortionChain: {breite: 246, spalten: 5, bild: ['toneHz', 'distortionDb'], knoepfe: [['distortionDb', 'Drive'], ['hardness', 'Härte'], ['asymmetry', 'Schiefe'], ['toneHz', 'Höhen'], ['mix', 'Mix'],
    ['splitHz', 'Grenze'], ['bodyDb', 'Körper'], ['biteHz', 'Biss'], ['tightness', 'Straff']]},
  saturation: {breite: 132, spalten: 2, bild: [null, 'driveDb'], knoepfe: [['driveDb', 'Drive'], ['mix', 'Mix']]},
  compressor: {breite: 204, spalten: 4, bild: ['thresholdDbfs', 'ratio'], knoepfe: [['thresholdDbfs', 'Schwelle'], ['ratio', 'Ratio'], ['kneeDb', 'Knie'], ['makeupDb', 'Pegel'], ['attackMs', 'Attack'], ['releaseMs', 'Release'], ['mix', 'Mix']]},
  movement: {breite: 246, spalten: 5, bild: ['tempo', 'depth'], knoepfe: [['tempo', 'Tempo'], ['depth', 'Tiefe'], ['width', 'Breite'], ['color', 'Farbe'], ['mix', 'Mix']]},
  gate: {breite: 380, spalten: 6, bild: null, knoepfe: [['stufen', 'Schritte'], ['laenge', 'Länge'], ['openMs', 'Auf\u2060'], ['closeMs', 'Zu'], ['gloss', 'Glanz'], ['depth', 'Tiefe']]},
  echo: {breite: 204, spalten: 4, bild: ['beats', 'length'], knoepfe: [['beats', 'Zeit'], ['length', 'Feedback'], ['damping', 'Dämpfung'], ['mix', 'Mix']]},
  hall: {breite: 168, spalten: 3, bild: ['length', 'damping'], knoepfe: [['length', 'Größe'], ['damping', 'Dämpfung'], ['mix', 'Mix']]},
});
const FILTERARTEN = Object.freeze([['lowpass', 'tiefpass', 'Tiefpass'], ['bandpass', 'bandpass', 'Bandpass'], ['highpass', 'hochpass', 'Hochpass']]);
/** Umlaufzeiten der Bewegung im Takt, in Schlägen. */
const UMLAUF = Object.freeze([[0.25, '1/16'], [0.5, '1/8'], [1, '1/4'], [2, '1/2'], [4, '1 T'], [8, '2 T'], [16, '4 T'], [32, '8 T']]);
const ECHOZEIT = Object.freeze([[0.125, '1/32'], [0.25, '1/16'], [0.375, '1/16.'], [0.5, '1/8'], [0.75, '1/8.'], [1, '1/4'], [1.5, '1/4.'], [2, '1/2'], [3, '1/2.'], [4, '1/1']]);
const SCHRITTZEIT = Object.freeze([[0.125, '1/32'], [1 / 6, '1/16 T'], [0.25, '1/16'], [1 / 3, '1/8 T'], [0.5, '1/8'], [1, '1/4']]);
const NAMEN = Object.freeze({distortionChain: 'Verzerrer', saturation: 'Wärme'});

/** Zwei Werte an einem Knopf: im Takt als Stufen, sonst frei. `richtung` sagt, wohin das Bild im Takt zieht. */
const UMLAUFPAAR = Object.freeze({tempo: {takt: 'rateBeats', frei: 'rateHz', stufen: UMLAUF, wort: 'Umlauf', titel: 'Tempo', taste: 'Umlauf im Takt', richtung: -1, schlaege: (hz, bpm) => bpm / 60 / hz}});
const paareVon = art => (art === 'movement' ? UMLAUFPAAR : spureffekt(art)?.paare) ?? {};
const paarVon = (art, feld) => paareVon(art)[feld] ?? null;
const imTakt = (paar, werte) => werte[paar.takt] > 0;
const paarWert = (paar, werte) => werte[imTakt(paar, werte) ? paar.takt : paar.frei];
function tafelVon(art) {
  const s = spureffekt(art); if (!s) return TAFEL[art];
  const wort = feld => s.worte?.[feld] ?? (feld === 'mix' ? 'Mix' : paarVon(art, feld)?.wort ?? s.regler.find(r => r.feld === feld).wort);
  return {...s.modul, knoepfe: s.modul.knoepfe.map(feld => [feld, wort(feld)])};
}
/** Wovon abhängt, welche Knöpfe ein Modul hat: Ändert es sich, wird neu gebaut. Listen (`stueck`) und die Folge der Vokale ändern daran nichts und behalten so die Tastatur. */
const bauMarke = e => [e.id, e.kind, ...Object.values(paareVon(e.kind)).map(p => imTakt(p, e.parameters ?? {})), ...(spureffekt(e.kind)?.wahlen ?? []).filter(w => !w.folge && !spureffekt(e.kind).stueck).map(w => e.parameters?.[w.feld])];

const klemme = (w, a, b) => Math.max(a, Math.min(b, w));
const baue = (tag, klasse, text = '') => Object.assign(document.createElement(tag), {className: klasse, textContent: text});
function taste(klasse, bild, label, groesse = 13) {
  const k = baue('button', klasse); k.type = 'button'; k.append(symbol(bild, groesse)); k.setAttribute('aria-label', label); k.title = label; return k;
}
const gedrueckt = (k, an) => { const w = String(an); if (k.getAttribute('aria-pressed') !== w) k.setAttribute('aria-pressed', w); };
const nameVon = art => NAMEN[art] ?? effektName(art);
/** Alle Werte eines Effekts flach: Mischung, Zeiten und die benannten Parameter. */
const werteVon = e => ({mix: e.mix, beats: e.beats, length: e.length, damping: e.damping, ...spurWerte(e)});
/** „Auf Vorgabe“ stellt darauf zurück und macht nichts plötzlich laut. Der Stand überlebt den Neubau eines Moduls. */
const GRUND = new Map();
export const grundstand = Object.freeze({
  /** Merkt den ersten Stand; ein Rezept (`gilt`) ersetzt ihn. Beim Takttor bringt es nur die Schritte mit. */
  merke(m, gilt = false) {
    const da = GRUND.get(m.marke); if (da && !gilt) return;
    GRUND.set(m.marke, structuredClone(da && m.art === 'gate' ? {...da, stepCount: m.werte.stepCount, stepBeats: m.werte.stepBeats, steps: m.werte.steps} : m.werte));
  },
  /** Der Wert für einen Knopf in seiner Anzeige. */
  wert(m, feld, faktor = 1) {
    const g = GRUND.get(m.marke), paar = paarVon(m.art, feld), takt = paar && imTakt(paar, m.werte), w = !g || (paar && takt !== imTakt(paar, g)) ? NaN : paar ? paarWert(paar, g) : feld === 'stufen' ? g.stepCount : feld === 'laenge' ? (g.steps?.find(s => s.level > 0)?.length ?? 0.6) * 100 : g[feld];
    return Number.isFinite(w) ? w * faktor : vorgabeVon(m.art, feld, faktor, m.werte);
  },
});
/** Was an einem Effekt zuletzt gemessen ist, bleibt über den Neubau seines Moduls und den Besuch einer anderen Spur hinweg stehen. */
const WEGE = new Map(), WEGE_HOECHSTENS = 96;
const wegVon = marke => {
  let s = WEGE.get(marke); if (s) return s;
  if (WEGE.size >= WEGE_HOECHSTENS) WEGE.delete(WEGE.keys().next().value); WEGE.set(marke, s = wegspeicher()); return s;
};
/** Nach so langer Stille beginnt ein Ton ohne laufendes Stück links, und so lange ohne Messung steht der Strich (ms). */
const PAUSE_MS = 400;
/** So lange braucht die Engine höchstens, bis sie einen neuen Stand des Projekts spielt. */
const UMBAU_MS = 2000;
/** Ein stilles Spektrum: Zwischen zwei Tönen bleibt der Klang im Bild und fällt nur. */
const STILLES_SPEKTRUM = new Uint8Array(BAENDER);
/** Sichert, was `hole` nennt, und danach noch einmal, falls es sich währenddessen geändert hat: hinaus gehen die erste und die
 * letzte Wahl, nicht jede dazwischen. */
export async function bisZurLetzten(hole, sichere) { for (let w = hole(), vor; w && w !== vor; w = hole()) { vor = w; await sichere(w); } }
/** Was gedreht oder gewählt, aber noch nicht gesichert ist: Die Kette zeigt es schon, damit kein Knopf zurückspringt, während der
 * vorige noch gesichert wird. Je Effekt zählt mit, wie viele Sicherungen laufen; nach der letzten gilt wieder das Projekt. */
export function vorgriff() {
  const liegt = new Map();
  return {
    lege(id, werte, beginnt) { const da = liegt.get(id) ?? {werte: {}, laufen: 0}; Object.assign(da.werte, werte); if (beginnt) da.laufen += 1; liegt.set(id, da); },
    endet(id) { const da = liegt.get(id); if (da && (da.laufen -= 1) <= 0) liegt.delete(id); },
    auf(id, e) { const da = liegt.get(id); if (!da) return e; const neu = {...e, parameters: {...e.parameters}}; for (const [k, w] of Object.entries(da.werte)) (OBEN.has(k) || k === 'enabled' || k === 'bypassed' ? neu : neu.parameters)[k] = w; return neu; },
  };
}
const naechste = (stufen, w) => stufen.reduce((a, s) => (Math.abs(s[0] - w) < Math.abs(a[0] - w) ? s : a));

/** Die Beschreibung eines Knopfs für `drehregler.js`; `faktor` zeigt Anteile als Prozent. */
function regler(art, feld, e) {
  const stufig = (stufen, name) => ({faktor: 1, par: {id: feld, name, einheit: '', min: stufen[0][0], max: stufen.at(-1)[0], vorgabe: stufen[3][0], kurve: 'lin', mitte: null, stufen: stufen.map(([wert, n]) => ({wert, name: n})), fein: 1}});
  if (art === 'echo' && feld === 'beats') return stufig(ECHOZEIT, 'Zeit');
  if (art === 'gate' && feld === 'laenge') return {faktor: 1, par: {id: feld, name: 'Länge', einheit: '%', min: 5, max: 100, vorgabe: 60, kurve: 'lin', mitte: null, stufen: null, fein: 1}};
  if (art === 'gate' && feld === 'stufen') return {faktor: 1, par: {id: feld, name: 'Schritte', einheit: '', min: 3, max: 32, vorgabe: 16, kurve: 'lin', mitte: null, stufen: Array.from({length: 30}, (_, i) => ({wert: i + 3, name: String(i + 3)})), fein: 1}};
  const paar = paarVon(art, feld); if (paar) return imTakt(paar, e.parameters) ? stufig(paar.stufen, paar.wort) : regler(art, paar.frei, e);
  const d = effektParameter(art).find(x => x.feld === feld), f = d.einheit === '%' ? 100 : 1; if (d.stufen) return stufig(d.stufen, d.wort);
  return {faktor: f, par: {id: feld, name: d.wort, einheit: {'Schläge': '', dBFS: 'dB', ':1': '', Q: ''}[d.einheit] ?? d.einheit, min: d.min * f, max: d.max * f, vorgabe: d.min * f, kurve: d.log || (d.einheit === 'Hz' && d.min > 0) ? 'log' : 'lin',
    mitte: d.min < 0 && d.max > 0 && d.max === -d.min ? 0 : null, stufen: null, fein: d.schritt * f, schreibe: d.schreibe ? w => d.schreibe(w / f, e.parameters) : undefined}};
}

/** Welche Felder des Effekts ein Knopf stellt: aus dem gezeigten Wert die Änderung. */
function aenderung(art, werte, feld, w) {
  const paar = paarVon(art, feld); if (paar) return {[imTakt(paar, werte) ? paar.takt : paar.frei]: w};
  if (feld === 'stufen') return {stepCount: Math.round(w)};
  if (feld === 'laenge') return {steps: alle32(werte.steps).map(s => ({...s, length: klemme(w / 100, 0.05, 1)}))};
  return {[feld]: w};
}
const OBEN = new Set(['mix', 'beats', 'length', 'damping']);
/** Womit ein Effekt den Klang lässt, wie er hineinging. Beim Verzerrer läuft der Bass unter der Grenze am Mix vorbei, mit eigenem Pegel. */
const ohneVon = art => (art === 'distortionChain' ? {mix: 0, bodyDb: 0} : {mix: 0});

/** Baut die Kette. `studio` ist das Objekt des Docks (`seq-dock.js`). */
export function ruesteEffektkette({host, studio}) {
  const wurzel = baue('div', 'mx fk'), reihe = baue('div', 'fk-reihe'), quelle = baue('section', 'fk-spur'), kette = baue('div', 'fk-kette'), rein = baue('section', 'fk-rein'), aus = baue('section', 'fk-aus');
  const meldung = baue('p', 'mx-meldung'); meldung.setAttribute('role', 'alert'); meldung.hidden = true;
  kette.setAttribute('role', 'list'); kette.setAttribute('aria-label', 'Effekte in Signalfolge'); rein.setAttribute('aria-label', 'Effekt einsetzen'); aus.setAttribute('aria-label', 'Ausgang der Spur');
  // Von links nach rechts der Weg des Tons: Spur, Effekte, Ausgang. Die Wahl steht am rechten Rand, neben der Kette und nicht in
  // ihr: Sie bleibt im Bild, auch wenn acht Effekte rollen, und an ihrer Stelle, wenn einer dazukommt.
  reihe.append(quelle, kette); wurzel.append(reihe, aus, rein, meldung); host.append(wurzel);

  const lies = name => (typeof studio[name] === 'function' ? studio[name]() : studio[name]) ?? null;
  const adr = () => lies('adresse') || 'global', projekt = () => studio.schreibweg?.projekt?.() ?? null;
  let nr = 0, sichtbar = false, stand = '', gezeigt = null, module = [], ab = [];
  const spurJetzt = () => spurenVon(projekt(), adr())[nr] ?? null;
  const sicht = vorgriff(), ort0 = (spur, id) => `${projekt()?.id}|${spur}|${id}`;
  const folge = () => { const spur = spurJetzt(); return (spur?.channel?.effects ?? []).map(e => sicht.auf(ort0(spur.id, e.id), e)); };
  const effekt = id => folge().find(e => e.id === id) ?? null;

  let uhr = 0;
  const melde = satz => { meldung.textContent = satz; meldung.hidden = !satz; clearTimeout(uhr); if (satz) uhr = setTimeout(() => { meldung.hidden = true; }, 5000); };

  // ── Taten: eine nach der anderen, Werte gesammelt ─────────────────────────────
  let kettenglied = Promise.resolve();
  const offen = new Map(), gewaehlt = new Map();
  const gesichert = (hier, spur, id) => (projekt()?.id === hier ? projekt()?.tracks?.find(t => t.id === spur)?.channel?.effects?.find(x => x.id === id) : null) ?? null;
  function tat(inhalt, option) {
    const spur = spurJetzt(), stimme = nr, hier = projekt()?.id; if (!spur) return;
    kettenglied = kettenglied.then(() => projekt()?.id === hier && studio.effektTat(stimme, {...inhalt, spurId: spur.id}, option)).catch(f => melde(String(f?.message ?? f))).then(() => stelle(true));
  }
  /** Eine Wahl: Vorlage, Schalter, Art. Sie ist sofort zu sehen; gesichert wird nebenher. Ein großes Projekt braucht dafür seine
   * Zeit, und was derweil dazukommt, geht zusammen hinaus: Schnelles Blättern verliert keinen Klick. */
  function waehle(id, oben, parameter = {}) {
    const spur = spurJetzt()?.id, stimme = nr, hier = projekt()?.id, schluessel = ort0(spur, id), da = gewaehlt.get(schluessel); if (!effekt(id)) return;
    gewaehlt.set(schluessel, {oben: {...da?.oben, ...oben}, parameter: {...da?.parameter, ...parameter}}); sicht.lege(schluessel, {...oben, ...parameter}, !da); stelle(true); if (da) return;
    kettenglied = kettenglied.then(() => bisZurLetzten(() => gewaehlt.get(schluessel), w => {
      const e = gesichert(hier, spur, id);
      return e && studio.effektTat(stimme, {tat: 'effektSetzen', effektId: id, spurId: spur, ...w.oben, ...(Object.keys(w.parameter).length > 0 && {parameters: {...structuredClone(e.parameters), ...w.parameter}})});
    })).catch(f => melde(String(f?.message ?? f))).then(() => { gewaehlt.delete(schluessel); sicht.endet(schluessel); stelle(true); });
  }
  /** Loslassen: `werte` trägt genau die gespeicherten Felder, die die Hand bewegt hat. */
  function behalte(id, werte) {
    const spur = spurJetzt()?.id, hier = projekt()?.id, schluessel = ort0(spur, id), da = offen.get(schluessel); sicht.lege(schluessel, werte, !da);
    if (da) { Object.assign(da.werte, werte); return; }
    const eintrag = {werte: {...werte}}; offen.set(schluessel, eintrag);
    const stimme = nr;
    kettenglied = kettenglied.then(() => {
      offen.delete(schluessel);
      const e = gesichert(hier, spur, id); if (!e) return null;
      const inhalt = {tat: 'effektSetzen', effektId: id, spurId: spur}, parameter = {};
      for (const [k, w] of Object.entries(eintrag.werte)) if (OBEN.has(k)) inhalt[k] = w; else parameter[k] = w;
      if (Object.keys(parameter).length) inhalt.parameters = {...structuredClone(e.parameters), ...parameter};
      // Führt eine Fahrt einen dieser Regler, geht sie mit dem Loslassen aus; unberührte Fahrten bleiben an.
      return studio.effektTat(stimme, inhalt, {wert: true, live: true, felder: Object.keys(eintrag.werte), fehler: () => false});
    }).catch(f => melde(String(f?.message ?? f))).then(() => { sicht.endet(schluessel); stelle(true); });
  }
  /** Die leichten Befehle einer Änderung: Schritte des Takttors einzeln, alles andere als Wert. */
  function live(id, werte) {
    const befehle = [];
    for (const [feld, w] of Object.entries(werte)) {
      if (feld === 'steps') { const vor = effekt(id)?.parameters?.steps ?? []; w.forEach((s, i) => { const k = schrittKode(i, s); if (!vor[i] || schrittKode(i, vor[i]) !== k) befehle.push(studio.effektLive(nr, id, 'step', k)); }); } else if (typeof w === 'number') befehle.push(studio.effektLive(nr, id, feld, w));
    }
    return befehle.filter(Boolean);
  }
  /** Ohne Kennung lehnt die Engine einen Befehl ab. Ein Zug gibt seinen selbst eine, Schalter und Tasten bekommen sie hier. */
  const senden = b => studio.effektSenden(Number.isSafeInteger(b.id) ? b : {...b, id: neueId()});

  // ── Der Pegel in den Fugen ────────────────────────────────────────────────────
  function pegelstrich(el, satz) { const c = baue('canvas', 'fk-pegel'); c.title = satz; c.setAttribute('aria-hidden', 'true'); el.append(c); return pegelBild(c); }
  let messung = null, klingt = false;
  /**
   * Verteilt ein Messbild auf die Module. Einen abgeschalteten Effekt rechnet die Engine nicht. Welche sie rechnet (`gebaut`), sagt nur ein
   * `echtes` Messbild, ohne Kette keinen: Ein Klick auf „an“ klingt erst nach dem Sichern.
   */
  function verteile(echt = false) {
    let laut = messung?.ein ?? 0, anders = false;
    for (const m of module) {
      const p = messung?.plaetze.get(m.kurz) ?? null; m.ein = laut; m.laut = laut = p?.pegel ?? laut; m.messung = p && Number.isFinite(p.jetzt) ? p : null;
      if (echt && m.gebaut !== !!p) { m.gebaut = !!p; anders = true; }
    }
    if (anders) klangGehoert();
  }

  /** Schreibt ein Messbild in die Streifen aller Module, jedes an seine Stelle im Takt. */
  const zeit = wegzeit(); let kopf = null, kopfUm = 0, tonUm = -PAUSE_MS, ausklang = false, skala = null, spektrumJetzt = null;
  function schreibeWeg(d) {
    const k = d.kette, um = performance.now(), plan = Number.isFinite(k?.tick), pause = um - tonUm > PAUSE_MS; if (d.da) tonUm = um;
    // Nach dem Stopp bleibt der letzte Takt stehen; der Nachhall schriebe sonst über ihn. Erst ein neuer Ton nach einer Pause beginnt links.
    if (plan) ausklang = true; else if (pause) ausklang = false;
    spektrumJetzt = d.da ? d.spektrum : plan || um - tonUm < PAUSE_MS ? STILLES_SPEKTRUM : null;
    if (!k || (!plan && (ausklang || !d.da && pause))) return;
    const [von, bis] = zeit.nimm(k.tick, d.huelleS, ort.bpm, pause); for (const m of module) m.weg?.s.schreibe(von, bis, m.ein, m.laut); kopf = bis; kopfUm = um;
  }
  function zeichneWeg(um) {
    if (um - kopfUm > PAUSE_MS) kopf = null;
    let spitze = 0; for (const m of module) if (m.weg) spitze = Math.max(spitze, m.weg.s.spitze());
    skala = wegSkala(skala, spitze); for (const m of module) m.weg?.zeichne(kopf, skala);
  }
  /**
   * Zu welchem Modul das Spektrum hinter der Kette noch gehört: zu dem, hinter dem nur noch Effekte stehen, die keine Obertöne machen. `hallt`:
   * Einer davon klingt nach. Es zählt, was die Engine rechnet: Ein Effekt ist im Weg, bis er wirklich aus ist, und das Filter selbst zeigt den
   * Klang erst, wenn er hindurchgeht.
   */
  function klangGehoert() {
    let bisHier = true, hallt = false;
    for (const m of module.toReversed()) {
      const war = m.hatKlang, imWeg = m.an || m.gebaut; m.hatKlang = m.gebaut === null ? null : bisHier && m.an && m.gebaut; m.hallt = hallt;
      if (m.hatKlang && war === false) m.bild?.beginnt();
      if (imWeg && !klangtreu(m.art)) bisHier = false; hallt ||= imWeg && hallend(m.art);
    }
  }

  // ── Ein Modul ────────────────────────────────────────────────────────────────
  function baueModul(e, platz) {
    const art = e.kind, t = tafelVon(art), el = baue('section', 'fk-modul'); el.dataset.art = art; el.dataset.effekt = e.id; el.setAttribute('role', 'listitem'); el.setAttribute('aria-label', `${platz + 1}: ${nameVon(art)}`);
    const m = {id: e.id, marke: `${projekt()?.id}|${e.id}`, art, el, werte: werteVon(e), knoepfe: new Map(), stellen: [], sofort: [], fahrten: new Map(), kurz: parseInt(fingerabdruck(e.id), 16), pegel: pegelstrich(el, `Pegel hinter ${nameVon(art)}`), ein: 0, laut: 0, messung: null, an: e.enabled !== false && e.bypassed !== true, gebaut: null, hatKlang: null, hallt: false, wartetBis: 0, trocken: null};
    grundstand.merke(m); el.style.setProperty('--breite', `${t?.breite ?? 150}px`);
    const kopf = baue('header', 'fk-kopf'), an = taste('mx-taste mx-an', FX_BILD[art] ?? 'fx', `${nameVon(art)} an oder aus`, 14), name = baue('h3', '', nameVon(art)), rechts = baue('div', 'mx-feldtasten');
    an.addEventListener('click', () => { const x = effekt(e.id); if (!x) return; const klingt = x.enabled !== false && x.bypassed !== true; waehle(e.id, {enabled: true, bypassed: klingt}); });
    m.stellen.push(x => { const klingt = x.enabled !== false && x.bypassed !== true; gedrueckt(an, klingt); el.dataset.an = String(klingt); m.an = klingt; });
    kopf.append(an, name, rechts); el.append(kopf); griffZumOrdnen(kopf, m, platz);
    if (t) {
      if (art === 'filter') for (const [wert, bild, wort] of FILTERARTEN) {
        const k = taste('mx-taste', bild, wort); k.addEventListener('click', () => waehle(e.id, {}, {mode: wert}));
        rechts.append(k); m.stellen.push(x => gedrueckt(k, x.parameters.mode === wert));
      }
      for (const paar of Object.values(paareVon(art))) {
        const k = taste('mx-taste', 'uhr', paar.taste); rechts.append(k); m.stellen.push(x => gedrueckt(k, imTakt(paar, x.parameters)));
        k.addEventListener('click', () => {
          const p = effekt(e.id)?.parameters; if (!p) return; const bpm = bpmVon(projekt(), adr());
          const neu = imTakt(paar, p) ? {[paar.takt]: 0, ...(paar.frei_aus && {[paar.frei]: paar.frei_aus(p[paar.takt], bpm)})} : {[paar.takt]: naechste(paar.stufen, paar.schlaege(p[paar.frei], bpm))[0]};
          waehle(e.id, {}, neu);
        });
      }
      if (spureffekt(art)?.stueck) m.stellen.push(tonwahl({art, nach: name, projekt, setze: neu => waehle(e.id, {}, neu)}));
      else for (const w of spureffekt(art)?.wahlen ?? []) if (!w.folge) wahltaste(rechts, m, w);
      for (const r of spureffekt(art)?.regler ?? []) if (r.schalter) schaltertaste(rechts, m, r);
      for (const r of spureffekt(art)?.regler ?? []) if (r.taste) stufentaste(rechts, m, r);
      if (art === 'gate') { stufentaste(rechts, m, {feld: 'stepBeats', stufen: SCHRITTZEIT, hilfe: 'Dauer eines Schritts'}); ausloeserWahl(kopf, m); }
      rezeptwahl(rechts, m);
      if (art === 'distortionChain') lagetaste(rechts, m);
      const schirm = baue('div', 'mx-schirm'), canvas = baue('canvas', 'mx-bild'), hand = baue('output', 'mx-hand'); canvas.setAttribute('aria-label', `${nameVon(art)}: Bild`);
      const strecke = baue('canvas', 'mx-klang'), ohr = baue('span', 'fk-ohr'); strecke.title = `Gedrückt halten: ohne ${nameVon(art)} hören. Gemessen über einen Takt: hell, was herauskommt, satt blau, was dazukommt, matt blau, was danach fehlt`; strecke.setAttribute('aria-hidden', 'true'); m.ohne = ohneHoeren(m, strecke);
      // Dass man ihn halten kann, sagt ein Kopfhörer. Im Mixer steht keiner: Dort zeigt der Streifen nur.
      ohr.append(symbol('kopfhoerer', 12)); ohr.setAttribute('aria-hidden', 'true'); schirm.dataset.klang = 'true'; schirm.append(strecke, canvas, hand, ohr); el.append(schirm);
      m.weg = wegBild(strecke, wegVon(m.marke), {leer: platz === 0}); m.bild = effektBild(canvas, art); m.hand = hand; m.canvas = canvas;
      // Beide Kennlinien stehen auf dem Pegel, der wirklich hineingeht.
      if (art === 'saturation' || art === 'distortionChain') { let spitze; m.dazu = () => ({spitze: inViertelDb(spitze)}); m.lebe = dt => { spitze = eingangsSpitze(spitze, m.ein, dt); }; }
      if (art === 'gate') schrittGriff(m, canvas); else bildGriff(m, canvas, t.bild);
      for (const w of spureffekt(art)?.wahlen ?? []) if (w.folge) folgeFelder(schirm, rechts, m, w);
      const knoepfe = t.knoepfe.filter(([feld]) => effektParameter(art)?.find(r => r.feld === feld)?.nur?.(e.parameters) ?? true);
      const tafel = baue('div', 'mx-regler fk-regler'); tafel.style.setProperty('--spalten', String(t.spalten ?? knoepfe.length)); tafel.style.setProperty('--anzahl', String(knoepfe.length)); el.append(tafel);
      for (const [feld, wort] of knoepfe) knopf(m, tafel, feld, wort, e);
    } else el.append(baue('p', 'fk-fremd', 'Dieses Gerät kennt diese Fassung nicht.'));
    const weg = taste('mx-taste fk-weg', 'x', `${nameVon(art)} entfernen`, 12); let geht = false; rechts.append(weg);
    weg.addEventListener('click', () => { if (geht) return; geht = true; tat({tat: 'effektEntfernen', effektId: e.id}); kettenglied.then(() => { geht = false; }); });
    el.addEventListener('keydown', ev => { if ((ev.key === 'Delete') && ev.target === kopf) { ev.preventDefault(); weg.click(); } });
    return m;
  }

  /** Eine Wahl mit Namen: Der Knopf zeigt, was gilt; ein Klick nimmt das Nächste, mit Umschalt das Vorige. */
  function wahltaste(ziel, m, w) {
    const k = baue('button', 'fk-wahl'); k.type = 'button'; k.title = `${w.wort}: ${w.hilfe}`; ziel.append(k);
    const platz = e => Math.max(0, w.optionen.findIndex(o => o.wert === e.parameters[w.feld]));
    k.addEventListener('click', ev => { const e = effekt(m.id); if (!e) return; const n = w.optionen.length; waehle(m.id, {}, {[w.feld]: w.optionen[(platz(e) + (ev.shiftKey ? n - 1 : 1)) % n].wert}); });
    m.stellen.push(e => { const o = w.optionen[platz(e)]; if (k.textContent !== o.kurz) { k.textContent = o.kurz; k.setAttribute('aria-label', `${w.wort}: ${o.wort}`); } });
  }
  /** Eine Dauer im Takt: Der Knopf zeigt sie, ein Klick nimmt die nächste, mit Umschalt die vorige. */
  function stufentaste(ziel, m, {feld, stufen, hilfe}) {
    const k = baue('button', 'fk-wahl'); k.type = 'button'; k.title = hilfe; ziel.append(k);
    const platz = () => stufen.indexOf(naechste(stufen, m.werte[feld]));
    k.addEventListener('click', ev => { if (!effekt(m.id)) return; const w = {[feld]: stufen[(platz() + (ev.shiftKey ? stufen.length - 1 : 1)) % stufen.length][0]}; stelleWerte(m, w); for (const b of live(m.id, w)) senden(b); behalte(m.id, w); });
    m.sofort.push(() => { const w = stufen[platz()][1]; if (k.textContent !== w) k.textContent = w; });
  }
  /** Eine Folge: sechzehn Felder am Fuß des Glases (`vokal-folge.js`), daneben im Kopf ihr Würfel. */
  function folgeFelder(schirm, ziel, m, w) {
    let schwebt = null;
    const folge = baueVokalFolge({wort: w.wort, zeige: neu => stelleWerte(m, {[w.feld]: neu}), schwebe: i => { schwebt = i; if (!ort.laeuft) male(); },
      // Eine Wahl wie eine Vorlage: Sie gilt sofort, und die Engine baut die Kette um. Steht sie schon so da, bleibt alles.
      behalte: (neu, danach) => { if (effekt(m.id)?.parameters[w.feld] !== neu) waehle(m.id, {}, {[w.feld]: neu}); danach(neu); }});
    schirm.append(folge.el); schirm.dataset.folge = 'true';
    const wurf = taste('mx-taste', 'chance', `${w.wort} würfeln`, 13); ziel.firstElementChild.after(wurf); wurf.addEventListener('click', folge.wuerfle);
    m.sofort.push(() => { m.werte[w.feld] = folge.setze(m.werte[w.feld] ?? w.optionen[0].wert); });
    /** Wo die Folge gerade steht. */
    const stelleJetzt = () => m.messung?.jetzt ?? ort.beat / m.werte.stepBeats;
    m.dazu = () => ({zeigt: ort.laeuft ? stelleJetzt() : schwebt ?? 0});
    m.lebe = () => folge.brenne(ort.laeuft ? stelleJetzt() : null);
  }
  /** Ein Schalter, den auch eine Fahrt umlegen kann. */
  function schaltertaste(ziel, m, r) {
    const k = taste('mx-taste', r.schalter, r.wort); k.title = `${r.wort}: ${r.hilfe}`; ziel.append(k);
    const zeige = w => gedrueckt(k, (w ?? m.werte[r.feld]) >= 0.5);
    k.addEventListener('click', () => { const w = {[r.feld]: m.werte[r.feld] >= 0.5 ? 0 : 1}; stelleWerte(m, w); for (const b of live(m.id, w)) senden(b); behalte(m.id, w); });
    m.sofort.push(() => zeige()); m.knoepfe.set(r.feld, {eingabe: k, stelle: () => zeige(), zerstoere() {}, fahre: zeige});
  }

  function knopf(m, ziel, feld, wort, e) {
    const {par, faktor} = regler(m.art, feld, e), kasten = baue('div', 'mx-knopf'), h = baue('div', 'dreh'), eingabe = baue('input', ''), zeiger = baue('span', 'zeiger');
    eingabe.type = 'range'; eingabe.setAttribute('aria-label', `${nameVon(m.art)}: ${par.name}`); zeiger.setAttribute('aria-hidden', 'true'); h.append(zeiger, eingabe); kasten.append(h, baue('span', 'mx-knopf-name', wort)); ziel.append(kasten);
    const paar = paarVon(m.art, feld);
    // Welche Bahn diesen Wert fährt: Lichtpunkt der Schleife und Menü am Regler lesen es hier.
    kasten.dataset.fahrtZiel = `${spurJetzt()?.id ?? ''}|${fxKennung(m.id, paar ? (imTakt(paar, m.werte) ? paar.takt : paar.frei) : feld)}`;
    const wertAus = () => (paar ? paarWert(paar, m.werte) : feld === 'stufen' ? m.werte.stepCount : feld === 'laenge' ? (m.werte.steps?.find(s => s.level > 0)?.length ?? 0.6) * 100 : m.werte[feld] * faktor);
    const zu = w => aenderung(m.art, m.werte, feld, w / faktor * (feld === 'laenge' ? faktor : 1));
    const lz = liveZug({element: eingabe, sende: senden, beiFehler: melde, live: w => live(m.id, zu(w)), ende: w => behalte(m.id, zu(w))});
    const g = ruesteDrehregler(eingabe, {parameter: par, wert: wertAus(), vorgabe: grundstand.wert(m, feld, faktor) ?? par.vorgabe,
      beiZug: w => { stelleWerte(m, zu(w)); lz.wert(w); }, beiEnde: w => { stelleWerte(m, zu(w)); lz.ende(w); }, beiAbbruch: w => { stelleWerte(m, zu(w)); lz.abbrechen(w); }});
    m.knoepfe.set(feld, {eingabe, griff: g, stelle: () => { if (!istGehalten(eingabe)) g.setze(wertAus(), {vonAussen: true}); }, zerstoere: () => lz.zerstoere(), vorgabe: () => g.setzeVorgabe(grundstand.wert(m, feld, faktor) ?? par.vorgabe),
      // Führt eine Fahrt diesen Wert, dreht der Zeiger mit und steht in Bernstein: jetzt.
      fahre: w => { if (istGehalten(eingabe)) return; if (w === null) { delete kasten.dataset.faehrt; g.setze(wertAus(), {vonAussen: true}); } else { kasten.dataset.faehrt = 'true'; g.setze(w * faktor, {vonAussen: true, faehrt: true}); } }});
  }
  /** Werte unter der Hand: das Bild folgt sofort, das Projekt erst beim Loslassen. */
  function stelleWerte(m, werte) { Object.assign(m.werte, werte); for (const f of m.sofort) f(); male(); }

  // ── Bilder als Griffe ────────────────────────────────────────────────────────
  function bildGriff(m, canvas, felder) {
    const [fx, fy] = felder, beschreibe = f => (f ? effektParameter(m.art).find(d => d.feld === (paarVon(m.art, f)?.frei ?? f)) : null);
    canvas.classList.add('fk-griff');
    const weg = (f, w, d) => {
      const paar = paarVon(m.art, f);
      if (paar && imTakt(paar, m.werte)) { const s = paar.stufen; return s[klemme(s.indexOf(naechste(s, w)) + (paar.richtung ?? 1) * Math.round(d * s.length * 1.25), 0, s.length - 1)][0]; }
      if (m.art === 'echo' && f === 'beats') { const i = ECHOZEIT.indexOf(naechste(ECHOZEIT, w)); return ECHOZEIT[klemme(i + Math.round(d * 12), 0, ECHOZEIT.length - 1)][0]; }
      const r = beschreibe(f), log = r.log || (r.einheit === 'Hz' && r.min > 0);
      return klemme(Math.round((log ? w * (r.max / r.min) ** d : w + (r.max - r.min) * d) / r.schritt) * r.schritt, r.min, r.max);
    };
    const wertVon = f => (paarVon(m.art, f) ? paarWert(paarVon(m.art, f), m.werte) : m.werte[f]);
    const setze = (x, y) => { const w = {}; if (fx && x !== null) Object.assign(w, aenderung(m.art, m.werte, fx, x)); if (fy && y !== null) Object.assign(w, aenderung(m.art, m.werte, fy, y)); return w; };
    const lz = liveZug({element: canvas, sende: senden, beiFehler: melde, live: w => live(m.id, w), ende: w => behalte(m.id, w)});
    /** Trägt diese Achse eine Fahrt? Dann rührt sie erst ein deutlicher Zug an: Ein Zittern quer dazu schaltet keine Fahrt aus. */
    const faehrt = f => { const name = f && Object.keys(aenderung(m.art, m.werte, f, 0))[0]; return !!name && !!projekt()?.automation?.some(b => b.effectId === m.id && b.parameter === name && b.enabled !== false); };
    const zugAb = new AbortController();
    let z = null;
    canvas.addEventListener('pointerdown', e => {
      if (e.button !== 0) return; e.preventDefault(); canvas.setPointerCapture(e.pointerId); radEnde();
      z = {x: e.clientX, y: e.clientY, wx: 0, wy: 0, vx: fx ? wertVon(fx) : 0, vy: fy ? wertVon(fy) : 0, vor: structuredClone(m.werte), zurueck: null, sprung: null, w: null, rx: 0, ry: 0, wach: {x: !faehrt(fx), y: !faehrt(fy)}}; z.zurueck = [z.vx, z.vy];
      // Beim Filter springt die Grenzfrequenz unter den Zeiger, sobald die Hand zieht: Die Fahrt beginnt dort, wo sie ist.
      if (m.art === 'filter') { const r = canvas.getBoundingClientRect(), a = klemme((e.clientX - r.left) / r.width, 0, 1); if (Math.abs(a - hzAnteil(z.vx)) * r.width > 12) z.sprung = Math.round(HZ_VON * (HZ_BIS / HZ_VON) ** a); }
    });
    canvas.addEventListener('pointermove', e => {
      if (!z) return; const f = e.shiftKey ? FEIN : 1, dx = e.clientX - z.x, dy = e.clientY - z.y; z.wx += dx * f; z.wy += dy * f; z.rx += dx; z.ry += dy; z.x = e.clientX; z.y = e.clientY;
      if (!z.w && Math.hypot(z.wx, z.wy) < 3) return;
      if (!z.wach.x && Math.abs(z.rx) >= Math.max(6, Math.abs(z.ry) / 4)) { z.wach.x = true; z.wx = 0; }
      if (!z.wach.y && Math.abs(z.ry) >= Math.max(6, Math.abs(z.rx) / 4)) { z.wach.y = true; z.wy = 0; }
      const x = fx && z.wach.x ? fx : null, y = fy && z.wach.y ? fy : null; if (!x && !y) return;
      if (x && z.sprung) { z.vx = z.sprung; z.sprung = null; }
      z.w = setze(x && weg(fx, z.vx, z.wx / Math.max(100, canvas.clientWidth)), y && weg(fy, z.vy, -z.wy / Math.max(80, canvas.clientHeight)));
      stelleWerte(m, z.w); lz.wert(z.w); zeigeHand(m, x, y);
    });
    const schluss = gut => { if (!z) return; const war = z; z = null; m.hand.textContent = ''; if (!war.w) return; if (gut) lz.ende(war.w); else { stelleWerte(m, war.vor); lz.abbrechen(setze(war.wach.x ? war.zurueck[0] : null, war.wach.y ? war.zurueck[1] : null)); } for (const k of m.knoepfe.values()) k.stelle(); };
    window.addEventListener('keydown', e => { if (e.key !== 'Escape' || !z || !canvas.isConnected) return; e.preventDefault(); e.stopPropagation(); schluss(false); }, {capture: true, signal: zugAb.signal});
    canvas.addEventListener('dblclick', e => { e.preventDefault(); const v = f => (f ? grundstand.wert(m, f) ?? wertVon(f) : 0), w = setze(v(fx), v(fy)); stelleWerte(m, w); lz.wert(w); lz.ende(w); for (const k of m.knoepfe.values()) k.stelle(); });
    canvas.addEventListener('pointerup', () => schluss(true)); canvas.addEventListener('pointercancel', () => schluss(false));
    // Strg und Rad stellen den senkrechten Wert wie an den Gerätebildern: jeder Schritt klingt, geschrieben wird, wenn die Hand ruht.
    const radweg = erstelleRadweg(); let ruht = 0;
    const radEnde = () => { if (!ruht) return; clearTimeout(ruht); ruht = 0; m.hand.textContent = ''; lz.ende(aenderung(m.art, m.werte, fy, wertVon(fy))); };
    canvas.addEventListener('wheel', e => {
      if (!fy || !stelltMitRad(e)) return; e.preventDefault(); e.stopPropagation(); const schritte = z ? 0 : radweg(e, fy); if (!schritte) return;
      const w = aenderung(m.art, m.werte, fy, weg(fy, wertVon(fy), schritte * (e.shiftKey ? 0.005 : 0.025))); stelleWerte(m, w); lz.wert(w); zeigeHand(m, null, fy); clearTimeout(ruht); ruht = setTimeout(radEnde, 350);
    }, {passive: false});
    const gedruckt = f => tafelVon(m.art).knoepfe.find(([feld]) => feld === f)?.[1] ?? beschreibe(f).wort;
    canvas.title = [fx && `${gedruckt(fx)} waagerecht`, fy && `${gedruckt(fy)} senkrecht`].filter(Boolean).join(', ');
    m.griffe = {zerstoere: () => { radEnde(); zugAb.abort(); lz.zerstoere(); }};
  }
  /**
   * Gedrückt gehalten klingt die Spur ohne diesen Effekt, beim Loslassen wieder mit ihm. Geschrieben wird nichts, und eine Bewegung der Hand
   * ist es nicht (`VERGLEICH`).
   *
   * Eine Fahrt gibt ihren Regler der Hand nur, bis ihr Muster von vorn beginnt; darum geht der trockene Wert im Lauf weiter hinaus (`haelt`).
   * Losgelassen gilt erst ihr Wert von jetzt, denn wo sie steht, stellt sie ihn nicht von selbst, und darunter der gespeicherte.
   */
  function ohneHoeren(m, strecke) {
    const ohne = ohneVon(m.art); let stimme = null;   // die Spur, an der er drückte: Wechselt sie derweil, geht der Rückweg trotzdem dorthin
    const lz = liveZug({sende: senden, beiFehler: melde, planen: fn => fn(), live: befehle => befehle}), fort = new AbortController();
    const befehle = (werte, mehr) => Object.entries(werte).map(([feld, w]) => { const b = studio.effektLive(stimme, m.id, feld, w); return b && {...b, ...mehr, [VERGLEICH]: true}; });
    const aus = quelle => Object.fromEntries(Object.keys(ohne).filter(feld => quelle?.[feld] !== undefined).map(feld => [feld, quelle[feld]]));
    const haelt = () => { if (stimme !== null) lz.wert(befehle(ohne)); };
    const los = () => {
      if (stimme === null) return;
      const gefahren = befehle(aus(m.gefahren)); if (gefahren.length) lz.wert(gefahren);
      lz.abbrechen(befehle(aus(m.werte), {griff: false})); stimme = m.trocken = null; delete m.el.dataset.vorher; male();
    };
    strecke.addEventListener('pointerdown', e => { if (e.button !== 0 || !m.an || stimme !== null) return; e.preventDefault(); strecke.setPointerCapture(e.pointerId); stimme = nr; m.trocken = ohne; m.el.dataset.vorher = 'true'; haelt(); male(); });
    for (const ende of ['pointerup', 'pointercancel', 'lostpointercapture']) strecke.addEventListener(ende, los);
    window.addEventListener('blur', los, {signal: fort.signal});
    return {haelt, weg: () => { los(); fort.abort(); }};
  }
  function zeigeHand(m, fx, fy) {
    const wort = f => { const {par, faktor} = regler(m.art, f, {parameters: m.werte}), paar = paarVon(m.art, f), w = paar ? paarWert(paar, m.werte) : m.werte[f]; return effektParameter(m.art).find(d => d.feld === f)?.schreibe?.(w, m.werte, true) ?? formatiere(par, w * faktor); };
    m.hand.textContent = [fx, fy].filter(Boolean).map(wort).join(' · ');
    for (const f of [fx, fy]) if (f) m.knoepfe.get(f)?.stelle();
  }
  /** Die Schritte des Takttors: Klick öffnet oder schließt, senkrecht zieht die Höhe, waagerecht bindet. */
  function schrittGriff(m, canvas) {
    canvas.classList.add('fk-schritte'); canvas.title = 'Klick öffnet oder schließt einen Schritt, ziehen stellt die Höhe, über die Grenze ziehen bindet';
    const lz = liveZug({element: canvas, sende: senden, beiFehler: melde, live: w => live(m.id, w), ende: w => behalte(m.id, w)});
    const ort = e => { const r = canvas.getBoundingClientRect(); return {i: klemme(Math.floor((e.clientX - r.left) / r.width * m.werte.stepCount), 0, m.werte.stepCount - 1), y: klemme(1 - (e.clientY - r.top - 4) / (r.height - 8), 0, 1)}; };
    let z = null;
    canvas.addEventListener('pointerdown', e => { if (e.button !== 0) return; e.preventDefault(); canvas.setPointerCapture(e.pointerId); m.werte.steps = alle32(m.werte.steps); z = {i: ort(e).i, x: e.clientX, y: e.clientY, art: null, vor: alle32(m.werte.steps)}; });
    canvas.addEventListener('pointermove', e => {
      if (!z) return; const dx = Math.abs(e.clientX - z.x), dy = Math.abs(e.clientY - z.y);
      if (!z.art) { if (Math.max(dx, dy) < 5) return; z.art = dy >= dx ? 'hoehe' : 'bindung'; }
      const o = ort(e), steps = alle32(z.vor);
      if (z.art === 'hoehe') { steps[z.i] = {...steps[z.i], level: Math.round(o.y * 20) / 20}; m.hand.textContent = `${z.i + 1} · ${Math.round(steps[z.i].level * 100)} %`; }
      else { const von = Math.min(z.i, o.i), bis = Math.max(z.i, o.i), hoch = Math.max(0.05, z.vor[z.i].level || 1); if (von !== bis) for (let k = von; k <= bis; k++) steps[k] = {...steps[k], level: hoch, tie: k < bis}; }
      stelleWerte(m, {steps}); lz.wert({steps}); z.w = {steps};
    });
    const schluss = gut => {
      if (!z) return; const war = z; z = null; m.hand.textContent = '';
      if (!gut) { stelleWerte(m, {steps: war.vor}); lz.abbrechen({steps: war.vor}); return; }
      if (!war.art) { const s = war.vor[war.i], steps = alle32(war.vor); steps[war.i] = s.level > 0 ? {...s, level: 0, tie: false} : {...s, level: 1}; war.w = {steps}; stelleWerte(m, war.w); lz.wert(war.w); }
      if (war.w) lz.ende(war.w);
    };
    const zugAb = new AbortController();
    window.addEventListener('keydown', e => { if (e.key !== 'Escape' || !z || !canvas.isConnected) return; e.preventDefault(); e.stopPropagation(); schluss(false); }, {capture: true, signal: zugAb.signal});
    canvas.addEventListener('pointerup', () => schluss(true)); canvas.addEventListener('pointercancel', () => schluss(false));
    m.griffe = {zerstoere: () => { zugAb.abort(); lz.zerstoere(); }};
  }

  /** Woher das Takttor seine Schritte nimmt: aus dem Takt oder aus den Anschlägen einer anderen Spur. */
  function ausloeserWahl(kopf, m) {
    const wahl = baue('select', 'fk-quelle'); wahl.setAttribute('aria-label', 'Auslöser'); wahl.title = 'Auslöser: der Takt oder die Anschläge einer Spur'; kopf.querySelector('h3').after(wahl);
    m.stellen.push(e => {
      const p = projekt(), selbst = spurJetzt()?.id, liste = spurenVon(p, adr()).filter(t => t.id !== selbst && t.content?.kind === 'instrument'), marke = liste.map(t => `${t.id}|${t.name}`).join('/');
      if (wahl.dataset.marke !== marke) { wahl.dataset.marke = marke; wahl.replaceChildren(new Option('Takt', ''), ...liste.map(t => new Option(t.name || t.id, t.id))); }
      const w = e.parameters.sourceTrackId ?? ''; if (wahl.value !== w) wahl.value = w;
    });
    wahl.addEventListener('change', () => { const e = effekt(m.id); if (!e) return; const parameters = {...structuredClone(e.parameters)}; if (wahl.value) parameters.sourceTrackId = wahl.value; else delete parameters.sourceTrackId; tat({tat: 'effektSetzen', effektId: m.id, parameters}); });
  }

  // ── Vorlagen: zwei Pfeile und der Name ───────────────────────────────────────────
  function rezeptwahl(ziel, m) {
    const liste = m.art === 'gate' ? TOR_VORLAGEN : effektRezepte(m.art); if (!liste) return;
    const kasten = baue('div', 'fk-rezept'), zurueck = taste('mx-taste', 'links', 'Vorige Vorlage', 10), wort = baue('output', ''), vor = taste('mx-taste', 'rechts', 'Nächste Vorlage', 10); kasten.append(zurueck, wort, vor); ziel.prepend(kasten);
    const passt = r => { const e = effekt(m.id); if (!e) return false; if (m.art === 'gate') { const p = r.parameters; return p.stepCount === e.parameters.stepCount && p.stepBeats === e.parameters.stepBeats && p.steps.every((s, i) => i >= p.stepCount || schrittKode(i, s) === schrittKode(i, e.parameters.steps[i])); } return Math.abs(r.mix - m.werte.mix) < 1e-6 && Object.entries(r.parameters).every(([k, w]) => m.werte[k] === w); };
    let platz = -1;
    const setze = d => { const e = effekt(m.id); if (!e) return; platz = (Math.max(platz, d > 0 ? -1 : 0) + d + liste.length) % liste.length; const r = liste[platz];
      if (m.art === 'gate') waehle(m.id, {}, vorlageAnwenden(e.parameters, r.kennung)); else waehle(m.id, {mix: r.mix}, r.parameters); };
    zurueck.addEventListener('click', () => setze(-1)); vor.addEventListener('click', () => setze(1));
    // Gezeigt wird, was unter der Hand liegt: Der erste Dreh macht aus einem Rezept ein eigenes. Seine Werte bleiben die Vorgabe.
    let gilt = -1;
    const zeige = () => { const i = liste.findIndex(passt); if (i >= 0) platz = i; if (i !== gilt) { gilt = i; if (i >= 0) { grundstand.merke(m, true); for (const k of m.knoepfe.values()) k.vorgabe?.(); } } const w = i >= 0 ? liste[i].wort : 'Eigen'; if (wort.textContent !== w) wort.textContent = w; };
    m.sofort.push(zeige); m.stellen.push(zeige);
  }

  /** Spielt eine zweite Spur dasselbe ohne Verzerrer, löschen sich beide im Bass aus. Nur dann steht die Taste da. */
  function lagetaste(ziel, m) {
    const k = taste('mx-taste', 'magnet', ''); let lage = null;
    m.stellen.push(() => {
      lage = saubereLage(projekt(), adr(), spurJetzt()?.id); if (!lage) return k.remove();
      if (!k.isConnected) ziel.prepend(k); k.title = `Ausrichten: „${lage.name || 'Die andere Spur'}“ spielt dasselbe ohne Verzerrer, und beide löschen sich im Bass aus`; k.setAttribute('aria-label', k.title);
    });
    // Gesagt wird nichts: Die Spur trägt danach links das Verzerrerzeichen, und die Taste ist weg.
    k.addEventListener('click', () => {
      const e = effekt(m.id), stimme = nr; if (!e || !lage) return;
      const inhalt = {tat: 'effektAnlegen', effekt: lageEffekt(e), spurId: lage.id};   // die andere Spur, darum nicht über `tat`
      kettenglied = kettenglied.then(() => studio.effektTat(stimme, inhalt)).catch(f => melde(String(f?.message ?? f))).then(() => stelle(true));
    });
  }

  // ── Ordnen: am Kopf ziehen ──────────────────────────────────────────────────
  function griffZumOrdnen(kopf, m, platz) {
    kopf.tabIndex = 0; kopf.setAttribute('aria-label', `${nameVon(m.art)}, Platz ${platz + 1}: Alt und Pfeile verschieben, Entf entfernt`);
    const nach = p => { if (p >= 0 && p < module.length && p !== platz) tat({tat: 'effektVerschieben', effektId: m.id, platz: p + 1}); };
    kopf.addEventListener('keydown', e => { if (!e.altKey || e.target !== kopf) return; const d = {ArrowLeft: -1, ArrowRight: 1}[e.key]; if (d) { e.preventDefault(); e.stopPropagation(); nach(platz + d); } });
    let z = null;
    kopf.addEventListener('pointerdown', e => { if (e.button !== 0 || e.target.closest('button')) return; kopf.setPointerCapture(e.pointerId); z = {x: e.clientX, orte: module.map(x => { const r = x.el.getBoundingClientRect(); return r.left + r.width / 2; }), ziel: platz, zieht: false}; });
    kopf.addEventListener('pointermove', e => {
      if (!z) return; const d = e.clientX - z.x; if (!z.zieht && Math.abs(d) < 5) return; z.zieht = true; m.el.dataset.wandert = 'true'; m.el.style.transform = `translateX(${d}px)`;
      const mitte = z.orte[platz] + d; z.ziel = z.orte.filter((x, i) => i !== platz && x < mitte).length;
      module.forEach((x, i) => { x.el.dataset.luecke = i === platz ? '' : z.ziel <= i && i < platz ? 'links' : z.ziel >= i && i > platz ? 'rechts' : ''; });
    });
    const los = gut => { if (!z) return; const war = z; z = null; m.el.style.transform = ''; delete m.el.dataset.wandert; for (const x of module) delete x.el.dataset.luecke; if (gut && war.zieht) nach(war.ziel); };
    kopf.addEventListener('pointerup', () => los(true)); kopf.addEventListener('pointercancel', () => los(false));
  }

  // ── Spur, Einsetzen, Ausgang ───────────────────────────────────────────────────
  const spurName = baue('h3', ''), spurBild = baue('span', 'fk-spurbild'), andere = baue('div', 'fk-andere'); quelle.append(spurBild, spurName, andere);
  const einPegel = pegelstrich(quelle, 'Pegel vor den Effekten');
  // Die Lücke liegt vor dem Modul, dessen Mitte rechts vom Zeiger steht; ohne Module nimmt die ganze Kette den Effekt auf.
  const wahl = baueEffektwahl({host: rein, arten: ARTEN, nameVon, zeichenVon: art => symbol(FX_BILD[art] ?? 'fx', 18), setze: (art, platz) => { const parameters = ausDemStueck(art, projekt()); tat({tat: 'effektAnlegen', art, ...(platz && {platz}), ...(parameters && {parameters})}); }, ziel: {
    platzBei(x, y) {
      const r = reihe.getBoundingClientRect(); if (!module.length || x < r.left || x > r.right || y < r.top || y > r.bottom) return null;
      return 1 + module.filter(m => { const k = m.el.getBoundingClientRect(); return k.left + k.width / 2 < x; }).length;
    },
    zeige(platz) { module.forEach((m, i) => { m.el.dataset.luecke = platz === null ? '' : i === platz - 1 ? 'links' : platz === module.length + 1 && i === module.length - 1 ? 'rechts' : ''; }); },
  }});
  const ausSchirm = baue('div', 'mx-schirm'), ausLinie = baue('canvas', 'mx-bild mx-spektrum'), ausBuehne = baue('div', 'mx-schirm fk-buehne'), ausWolke = baue('canvas', 'mx-bild mx-stereobild');
  ausSchirm.append(ausLinie); ausBuehne.append(ausWolke); aus.append(ausSchirm, ausBuehne); aus.hidden = true;
  const bildAus = spektrum(ausLinie, {zahlen: true}), wolke = stereobild(ausWolke, {zahlen: true});
  let abgriffAb = null, abgriffMarke = '';
  function abgriff(an) {
    const marke = an ? `${adr()}|${nr}` : ''; if (marke === abgriffMarke) return;
    abgriffAb?.(); abgriffAb = null; abgriffMarke = marke; bildAus.leere(); wolke.leere(); messung = spektrumJetzt = kopf = null; klingt = false; for (const m of module) m.gebaut = m.hatKlang = null; verteile(); if (!an) return;
    abgriffAb = abonniere({quelle: 'spur', seqDeck: adr(), stimme: nr}, d => {
      const da = d.absage !== true; if (aus.hidden === da) aus.hidden = !da; if (da) { bildAus.zeige(d); wolke.zeige(d); }
      messung = d.kette; klingt = d.da; verteile(d.quelle !== null); schreibeWeg(d);
    }, {bilder: 60});
  }
  function zeigeSpur(p) {
    const g = studio.geraetDerSpur?.(nr), name = studio.name?.(nr) ?? spurJetzt()?.name ?? '';
    if (spurName.textContent !== name) spurName.textContent = name;
    const bild = g?.symbol ?? `${name} ${spurJetzt()?.content?.instrument?.name}`; if (spurBild.dataset.bild !== bild) { spurBild.dataset.bild = bild; spurBild.replaceChildren(g ? symbol(bild, 18) : spurSymbol(spurJetzt(), 18)); }
    const farbe = `var(--${notenFarbe(g ? geraetFarbeVon(g.art) : STIMMFARBEN[nr % 8])})`;
    if (spurBild.style.getPropertyValue('--spur') !== farbe) spurBild.style.setProperty('--spur', farbe);
    // Die übrigen Spuren mit Effekten: ein Klick wechselt dorthin.
    const liste = spurenVon(p, adr()).map((t, i) => ({t, i})).filter(({t, i}) => i !== nr && t.channel?.effects?.length), marke = JSON.stringify(liste.map(({t, i}) => [i, t.name, t.channel.effects.map(e => e.kind)]));
    if (andere.dataset.marke === marke) return; andere.dataset.marke = marke;
    andere.replaceChildren(...liste.map(({t, i}) => { const k = baue('button', ''); k.type = 'button'; k.title = studio.name?.(i) ?? t.name; k.append(baue('span', '', k.title), ...t.channel.effects.slice(0, 3).map(e => symbol(FX_BILD[e.kind] ?? 'fx', 11))); k.addEventListener('click', () => studio.waehleStimme(i)); return k; }));
  }

  // ── Stand zeigen ───────────────────────────────────────────────────────────────
  /** Ein eben eingesetztes Modul rollt ganz ins Bild; ist es breiter als der Platz, steht sein Anfang links, neben dem stehenden Spurnamen. */
  const rolleZu = el => requestAnimationFrame(() => { const r = reihe.getBoundingClientRect(), k = el.getBoundingClientRect(), fest = quelle.offsetWidth, x = reihe.scrollLeft + k.left - r.left - fest; reihe.scrollLeft = Math.min(x, Math.max(reihe.scrollLeft, x + fest + k.width - reihe.clientWidth)); });
  let gebaut = null;   // die Spur, deren Module dastehen
  function stelle(erzwungen = false) {
    const p = projekt(), spur = spurJetzt();
    if (!sichtbar || (!erzwungen && p === gezeigt)) return;
    gezeigt = p; wurzel.dataset.leer = String(!spur); if (!spur) return;
    zeigeSpur(p);
    const liste = folge(), neu = JSON.stringify([adr(), spur.id, liste.map(bauMarke)]);
    if (neu !== stand) {
      const kannte = gebaut === spur.id && new Set(module.map(m => m.id)); gebaut = spur.id;
      stand = neu; for (const m of module) { for (const k of m.knoepfe.values()) k.zerstoere(); m.griffe?.zerstoere(); m.ohne?.weg(); }
      module = liste.map(baueModul); kette.replaceChildren(...module.map(m => m.el)); wurzel.dataset.ohne = String(!module.length); verteile();
      // Eine andere Spur beginnt vorn, nicht mitten in ihrer Kette.
      if (!kannte) requestAnimationFrame(() => { reihe.scrollLeft = 0; });
      const frisch = kannte ? module.filter(m => !kannte.has(m.id)) : []; if (frisch.length === 1) rolleZu(frisch[0].el);
    }
    liste.forEach((e, i) => {
      const m = module[i]; if (m.canvas && istGehalten(m.canvas)) return;
      const werte = [...m.knoepfe.values()].some(k => istGehalten(k.eingabe)) ? m.werte : werteVon(e);
      // Was sich hier ändert, spielt die Engine noch nicht. Das Ende einer eigenen Wahl ist bekannt; Rückgängig und der Agent melden keins.
      m.wartetBis = gewaehlt.has(ort0(spur.id, e.id)) ? Infinity : JSON.stringify(werte) !== JSON.stringify(m.werte) ? performance.now() + UMBAU_MS : m.wartetBis === Infinity ? 0 : m.wartetBis; m.werte = werte;
      for (const k of m.knoepfe.values()) k.stelle(); for (const f of m.sofort) f(); for (const f of m.stellen) f(e);
    });
    wahl.stelle({voll: liste.length >= HOECHSTENS, drin: new Set(liste.map(e => e.kind))});
    klangGehoert(); male();
  }

  // ── Zeichnen ────────────────────────────────────────────────────────────────
  let ort = {laeuft: false, beat: 0, sekunden: 0, bpm: 120}, bildNr = 0, vorher = 0, gefahrenUm = 0, thema = '';
  const maleJetzt = () => { for (const m of module) m.bild?.zeichne(m.gefahren || m.dazu || m.trocken ? {...m.werte, ...m.gefahren, ...m.dazu?.(), ...m.trocken} : m.werte, ort); zeichneWeg(performance.now()); };
  const male = () => { if (!bildNr && sichtbar) bildNr = requestAnimationFrame(() => { bildNr = 0; maleJetzt(); }); };
  /** Die Fahrten des klingenden Musters auf diese Effekte: je Bild ihr Wert, gesucht nur bei neuem Projekt oder Muster. */
  let fahrtMarke = null, fahrtMuster = null;
  /** Der Knopf zu einem gefahrenen Wert; eine freie Zeit sitzt am Knopf ihres Paars. */
  const knopfZu = (m, feld) => m.knoepfe.get(feld) ?? m.knoepfe.get(Object.entries(paareVon(m.art)).find(([, p]) => p.frei === feld && !imTakt(p, m.werte))?.[0]);
  function fahre(bild) {
    const muster = bild.spielt && Number.isFinite(bild.klingtTick) ? bild.klingt ?? null : null, spur = spurJetzt()?.id;
    if (fahrtMarke !== gezeigt || fahrtMuster !== muster) {
      fahrtMarke = gezeigt; fahrtMuster = muster;
      for (const m of module) {
        const war = m.fahrten; m.fahrten = new Map(); if (!war.size && !muster) continue;
        if (muster) for (const d of effektParameter(m.art) ?? []) { const k = fxKennung(m.id, d.feld), bahn = fahrtBahn(gezeigt, spur, k, muster), par = bahn && fxParam(gezeigt, spur, fxAus(k)); if (par) m.fahrten.set(d.feld, {bahn, par}); }
        for (const feld of war.keys()) if (!m.fahrten.has(feld)) knopfZu(m, feld)?.fahre(null);
        if (!m.fahrten.size) m.gefahren = null;
      }
    }
    // Was unter der Hand gerade erst schwingt, steht noch in keinem Projekt: Es geht der Fahrt vor.
    const hand = muster ? vorschauAn(spur).map(([kennung, w]) => [fxAus(kennung), w]).filter(([fx]) => fx) : [];
    for (const m of module) {
      const lose = new Map(hand.filter(([fx]) => fx.effektId === m.id).map(([fx, w]) => [fx.feld, w])), war = m.lose ?? lose;
      m.lose = lose;
      for (const feld of war.keys()) if (!lose.has(feld) && !m.fahrten.has(feld)) { knopfZu(m, feld)?.fahre(null); m.gefahren = null; }
      if (!m.fahrten.size && !lose.size) continue;
      m.gefahren = {};
      for (const feld of new Set([...m.fahrten.keys(), ...lose.keys()])) {
        const f = m.fahrten.get(feld), w = lose.get(feld) ?? fahrtWertBei(f.bahn, f.par, bild.klingtTick);
        if (w === null || istGehalten(m.canvas) || istGehalten(knopfZu(m, feld)?.eingabe)) continue;
        m.gefahren[feld] = w; knopfZu(m, feld)?.fahre(w);
      }
    }
  }
  function zeichne(bild) {
    if (!sichtbar) return;
    if (projekt() !== gezeigt) stelle();
    const ppq = gezeigt?.ppq || 960, laeuft = bild.spielt === true, war = ort.laeuft, jetzt = performance.now(), dt = Math.min(0.1, (jetzt - vorher) / 1000), farben = document.documentElement.dataset.thema;
    vorher = jetzt; ort = neuerOrt(ort, {laeuft, beat: (bild.klingtTick ?? bild.tick ?? 0) / ppq, sekunden: jetzt / 1000, bpm: bpmVon(gezeigt, adr(), bild.klingt)});
    // Knöpfe einer Fahrt und ganze Bilder dreißigmal je Sekunde; Marken und Pegel in jedem Bildschirmbild.
    if (war !== laeuft || thema !== farben || (laeuft && jetzt - gefahrenUm > 30)) { gefahrenUm = jetzt; thema = farben; fahre(bild); maleJetzt(); for (const m of module) m.ohne?.haelt(); }
    einPegel.zeichne(dt, messung?.ein ?? 0, jetzt);
    for (const m of module) { m.bild?.lebe(dt, ort, laeuft || klingt ? m.messung : null, m.hatKlang ? spektrumJetzt : null, m.hallt, jetzt < m.wartetBis); m.lebe?.(dt); m.pegel.zeichne(dt, m.laut, jetzt); }
    zeichneWeg(jetzt);
  }
  ab.push(studio.beiBild?.(zeichne) ?? (() => {}), studio.schreibweg?.abonniere?.(() => requestAnimationFrame(() => stelle())) ?? (() => {}));
  const beobachter = new ResizeObserver(() => male()); beobachter.observe(wurzel);
  // Das Rad rollt die Kette waagerecht, wenn sie breiter ist als ihr Platz; in einem niedrigen Dock rollt es sie wie üblich hinunter.
  reihe.addEventListener('wheel', e => { if (e.ctrlKey || reihe.scrollHeight > reihe.clientHeight + 1 || reihe.scrollWidth <= reihe.clientWidth || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return; e.preventDefault(); reihe.scrollLeft += e.deltaY; }, {passive: false});

  return {
    sichtbar(ja) { sichtbar = ja === true; if (sichtbar) { ort = {...ort, laeuft: true, erst: false}; nr = lies('stimme') ?? nr; stelle(true); } abgriff(sichtbar); },
    auswahl(neu) { if (neu === nr) return; nr = neu; if (sichtbar) { stelle(true); abgriff(true); } },
    /** Stellt die Kette der Spur hin und malt sie einmal, bevor jemand den Reiter öffnet. */
    * vorbauen(neu) {
      if (Number.isInteger(neu)) nr = neu;
      sichtbar = true; try { stelle(true); } finally { sichtbar = false; }
      yield; yield;
      if (!sichtbar) maleJetzt();
    },
    weg() { sichtbar = false; abgriff(false); cancelAnimationFrame(bildNr); beobachter.disconnect(); clearTimeout(uhr); bildAus.weg(); wolke.weg(); for (const f of ab) f?.(); for (const m of module) { for (const k of m.knoepfe.values()) k.zerstoere(); m.griffe?.zerstoere(); m.ohne?.weg(); } wurzel.remove(); },
  };
}

/** Der Werkswert eines Knopfs: der neutrale oder übliche Wert. */
function vorgabeVon(art, feld, faktor, werte) {
  const s = spureffekt(art), paar = paarVon(art, feld), platz = paar ? (imTakt(paar, werte) ? paar.takt : paar.frei) : feld;
  if (s) return (feld === 'mix' ? s.mix : s.regler.find(r => r.feld === platz).vorgabe) * faktor;
  const w = {filter: {cutoffHz: 1000, resonanceQ: Math.SQRT1_2, mix: 1}, saturation: {driveDb: 0, mix: 1}, compressor: {thresholdDbfs: -12, ratio: 4, attackMs: 10, releaseMs: 100, kneeDb: 6, makeupDb: 0, mix: 1},
    distortionChain: {splitHz: 150, bodyDb: 0, biteHz: 500, distortionDb: 24, hardness: 0.25, asymmetry: 0.15, toneHz: 6500, tightness: 0.5, mix: 0.8}, movement: {depth: 1, width: 1, color: 0, mix: 0.5, tempo: null},
    gate: {openMs: 3, closeMs: 25, gloss: 0, depth: 1, stufen: 16, laenge: 60}, echo: {beats: 0.5, length: 0.4, damping: 0.5, mix: 0.3}, hall: {length: 0.4, damping: 0.5, mix: 0.3}}[art]?.[feld];
  return typeof w === 'number' ? w * faktor : null;
}

dockReiterAnmelden({id: 'effekte', name: 'Effekte', symbol: 'kette', reihe: 35, bauen: (ziel, studio) => ruesteEffektkette({host: ziel, studio})});
