// Die Front von Charon, der Acid-Bassmaschine.
//
// Der Reglerteil kommt aus `geraet-instrument.js`: eine Reihe aus fünf Modulen mit großem Display (Quelle, Filter, Zeit,
// Drive, Ausgang).
import * as N from './geraet-noten.js';
import { konstanten } from './geraet-katalog.js';
import { erstelleSchrittfeld } from './schrittfeld.js';
import { symbol } from './symbole.js';
import { notenName } from './piano-roll.js';
import {
  TRACKER_TASTEN, anspielen, ersterTakt, geraetWerteAus, musterJetzt, musterMarke, rasterTakt, rolleZuSpur, trackerTon,
} from './geraet-regler.js';
import { meldezeile, taktBlaetterer } from './geraet-front-trommel.js';
import * as W from './geraet-werkzeuge.js';
import { baueInstrument } from './geraet-instrument.js';
import './geraet-bild-saeure.js';

/** Oktaven der Schrittaufnahme: C1 (24) bis C4 (60), der Tonumfang der Gerätenoten. */
const OKTAVE_MIN = 1;
const OKTAVE_MAX = 4;

/** Die Malwerkzeuge der Tonzeile: Ton setzen (Vorgabe), den Ton davor halten, Pause. */
const ACID_WERKZEUGE = Object.freeze(['stift', 'halten', 'radierer']);

/** Kennung einer Stufe (`stufenVon`) → Symbol des Schalters; Name und Wert kommen weiter aus dem Katalog. */
const STUFEN_SYMBOLE = Object.freeze({ saw: 'saege', square: 'rechteck', soft: 'kennweich', hard: 'kennhart', asym: 'kennasym' });
/** Stufensymbole je Regler: Kern `hades`/`diode`, Akzent-Sog `kurz`/`treppe`. */
const STUFEN_SYMBOLE_JE = Object.freeze({
  'acid.kern': { hades: 'kernhades', diode: 'kerndiode' },
  'acid.sweepSpeed': { kurz: 'sogkurz', treppe: 'sogtreppe' },
  // Zwei oder vier geglättete Werte je Sprung der Welle.
  'acid.oscillator': { roh: ['saege', 'roh'], fein: ['saege', 'fein'] },
});

/**
 * Die Abschnittsfelder von Charon in Signalfolge: Der Drive sitzt hinter Filter und Verstärker, der Pegel ist der
 * Ausgang. Der Akzent steht im Zeitfeld, weil das Zeitbild die Akzentkurve zeigt.
 */
const ABSCHNITTE = Object.freeze([
  { kennung: 'quelle', titel: 'Quelle', symbol: 'stimmung', farbe: 'quelle', bild: 'welle', bildName: 'Welle',
    wahl: ['acid.waveform', 'acid.oscillator'], knoepfe: ['acid.tuneSemitones', 'acid.overdriveDb', 'acid.subLevel'] },
  { kennung: 'filter', titel: 'Filter', symbol: 'tiefpass', farbe: 'filter', bild: 'filter', bildName: 'Filterkurve',
    wahl: 'acid.kern', haupt: 'filter.baseHz',
    knoepfe: ['filter.baseHz', 'filter.resonance', 'acid.envOctaves', 'filter.keyTrack', 'acid.bite', 'acid.scream'] },
  { kennung: 'zeit', titel: 'Zeit', symbol: 'huellkurve', farbe: 'zeit', bild: 'abklingen',
    bildName: 'Ein Takt der Spur: Filter, Ton und Pegel jeder Note', haupt: 'acid.decaySeconds', uebrige: true,
    wahl: 'acid.sweepSpeed', knoepfe: ['acid.decaySeconds', 'acid.accentAmount', 'acid.slideTauSeconds',
      'acid.accentDecaySeconds', 'acid.attackSeconds', 'acid.ampDecaySeconds', 'acid.velocity'] },
  { kennung: 'drive', titel: 'Drive', symbol: 'drive', farbe: 'dynamik', bild: 'kennlinie', bildName: 'Drive-Kennlinie',
    wahl: 'acid.driveArt', haupt: 'acid.driveDb', knoepfe: ['acid.driveDb', 'acid.driveTon', 'pegelDb'] },
]);

/** „Abklingen“ bleibt die Filterhüllkurve, „Ausklang“ der Verstärker. */
const ANZEIGENAMEN = Object.freeze({ 'acid.driveTon': 'Höhen', 'acid.accentDecaySeconds': 'Akzentzeit', 'acid.oscillator': 'Kanten' });

/** Bild je Stufe: Symbol (und Kurzwort) aus den Tabellen oben, in der Form des Instruments. */
const alsBild = (tafel) => Object.fromEntries(Object.entries(tafel).map(([k, v]) => [k, [v].flat()]));

/** Welche Rolle jeder Regler im Bild seines Moduls spielt (`geraet-modulbild.js`). */
const BILD = Object.freeze({
  quelle: { bild: 'saeure', aus: null, r: { form: 'acid.waveform', stimmung: 'acid.tuneSemitones', vorstufe: 'acid.overdriveDb', unterton: 'acid.subLevel' } },
  filter: { bild: 'filter' },
  zeit: { bild: 'saeurezeit', r: { abklingen: 'acid.decaySeconds', ausklang: 'acid.ampDecaySeconds', anstieg: 'acid.attackSeconds', akzent: 'acid.accentAmount',
    akzentzeit: 'acid.accentDecaySeconds', gleiten: 'acid.slideTauSeconds', sog: 'acid.sweepSpeed', anschlag: 'acid.velocity' } },
  drive: { bild: 'verzerrung', r: { drive: 'acid.driveDb', art: 'acid.driveArt', ton: 'acid.driveTon' } },
});

/** Der Plan des Instruments (`geraet-instrument.js`): groß die drei, mit denen eine Säurelinie lebt. */
export const CHARON_PLAN = Object.freeze({
  kennung: 'charon', modell: 'acid', hub: 'acid.envOctaves',
  haupt: ['filter.baseHz', 'filter.resonance', 'acid.decaySeconds'], eineReihe: true,
  gruppen: ABSCHNITTE.map((a) => ({ kennung: a.kennung, name: a.titel, symbol: a.symbol, schalter: a.wahl, regler: a.knoepfe, ...BILD[a.kennung] })),
  stufeBild: alsBild(STUFEN_SYMBOLE),
  stufenJe: Object.fromEntries(Object.entries(STUFEN_SYMBOLE_JE).map(([k, v]) => [k, alsBild(v)])),
  namen: ANZEIGENAMEN,
  // Die Vorstufe formt nur die Säge: Am Rechteck tritt ihr Knopf zurück, sein Wert bleibt.
  ruht: { 'acid.overdriveDb': (wert) => (Math.round(wert('acid.waveform')) === 1 ? 'Wirkt an der Säge.' : ''),
    'acid.driveTon': (wert, faehrt) => (wert('acid.driveDb') > 0 || faehrt('acid.driveDb') ? '' : 'Wirkt, sobald „Drive“ aufgedreht ist.') },
});

/** Die Tonkontur einer Vorlage als SVG: 16 Balken, Höhe = Ton, gehaltene Schritte gedämpft, Pause leer. */
function tonVorlageSvg(vorlage, doc = document) {
  const NS = 'http://www.w3.org/2000/svg';
  const svg = doc.createElementNS(NS, 'svg');
  svg.setAttribute('class', 'gf-vorlage-bild gf-vorlage-ton');
  svg.setAttribute('width', '63');
  svg.setAttribute('height', '14');
  svg.setAttribute('viewBox', '0 0 63 14');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  const spalten = Array(16).fill(null);
  const toene = (vorlage?.noten ?? []).filter((v) => Number.isFinite(v.tonhoehe));
  const min = Math.min(...toene.map((v) => v.tonhoehe));
  const max = Math.max(...toene.map((v) => v.tonhoehe));
  const hoehe = (ton) => (max > min ? 4 + Math.round(((ton - min) / (max - min)) * 10) : 9);
  for (const v of toene) {
    const s = Math.round(Number(v.schritt));
    if (!Number.isFinite(s) || s < 1) continue;
    const i = (s - 1) % 16;
    spalten[i] = { h: hoehe(v.tonhoehe), gehalten: false };
    const weiter = Math.max(0, Math.ceil((Number(v.laengeTicks) || 0) / 240) - 1);
    for (let k = 1; k <= weiter && i + k < 16; k += 1) spalten[i + k] ??= { h: hoehe(v.tonhoehe), gehalten: true };
  }
  spalten.forEach((sp, x) => {
    const r = doc.createElementNS(NS, 'rect');
    r.setAttribute('x', String(x * 4));
    r.setAttribute('width', '3');
    if (sp) {
      r.setAttribute('y', String(14 - sp.h));
      r.setAttribute('height', String(sp.h));
      r.setAttribute('class', sp.gehalten ? 'gf-vorlage-punkt gf-vorlage-gehalten' : 'gf-vorlage-punkt');
    } else {
      r.setAttribute('y', '13');
      r.setAttribute('height', '1');
      r.setAttribute('class', x % 4 === 0 ? 'gf-vorlage-leer gf-vorlage-viertel' : 'gf-vorlage-leer');
    }
    svg.append(r);
  });
  return svg;
}

/**
 * @param {HTMLElement} huelle
 * @param {{ geraet: object, artInfo: object, katalog: object, schreibweg: object, sende: Function, ort?: object,
 * klaviatur?: { abonniere: (fn: (e: { pitch: number, umschalt?: boolean }) => void) => () => void },
 * zustand: object, merke: (teil: object) => void }} ctx
 * @param {{ klasse?: string, regler?: (platz: HTMLElement, hilfen: object) => { aktualisiere(): void, zerstoere():
 *   void } }} [optionen] Ein anderes Tongerät baut seinen Reglerteil selbst und teilt mit Charon Schrittfeld,
 *   Werkzeugzeile und Schrittaufnahme.
 */
export function frontAcid(huelle, ctx, optionen = {}) {
  const { artInfo, katalog, schreibweg, sende = () => {}, ort, klaviatur } = ctx;
  const ac = new AbortController();
  const s = { signal: ac.signal };
  const konst = konstanten(katalog);
  let n = 0;
  const kennung = () => schreibweg?.neueKennung?.() ?? `geraet-note:${Date.now().toString(36)}-${(n += 1)}`;
  const geraetJetzt = () => schreibweg?.projekt?.()?.extensions?.beatgeraete?.liste?.find((g) => g.id === ctx.geraet.id)
    ?? ctx.geraet;
  const rolle = artInfo.rollen?.[0];
  const spurId = () => rolleZuSpur(geraetJetzt())[rolle?.rolle] ?? null;
  // Mit eigenem Reglerteil baut die Front keine Knöpfe aus der Tafel.
  const tafel = optionen.regler ? [] : (katalog?.klangarten?.find((k) => k.name === rolle?.klangart)?.parameter ?? []);
  let takt = ersterTakt(ort?.aktuell?.(), ctx.zustand.takt);
  let oktave = 2;
  let letzterTon = 12 * (oktave + 1);
  let aufnahme = false;
  let mitziehen = true;
  let laufTakt = null;
  let laufSchritt = null;
  let malwerkzeug = ACID_WERKZEUGE.includes(ctx.zustand.werkzeug) ? ctx.zustand.werkzeug : 'stift';
  /** Der letzte Ton aus den Trackertasten: Dieselbe Taste kommt über die Studio-Klaviatur nicht ein zweites Mal. */
  let eigeneTaste = { ton: null, zeit: -Infinity };
  const knoepfe = new Set();

  const wurzel = document.createElement('div');
  wurzel.className = optionen.klasse ? `gf gf-acid ${optionen.klasse}` : 'gf gf-acid';
  huelle.classList?.add('gi-huelle');
  huelle.append(wurzel);

  // ── Regler ───────────────────────────────────────────────────────────────────────────────────────
  const regler = document.createElement('div');
  regler.className = 'gf-eigene-regler';
  regler.setAttribute('role', 'group');
  regler.setAttribute('aria-label', 'Klang');
  wurzel.append(regler);
  // Ein eigener Reglerteil verhält sich wie ein Knopf: `aktualisiere` nach jedem Schreiben, `zerstoere` am Ende.
  if (optionen.regler) knoepfe.add(optionen.regler(regler, { geraetJetzt, spurId, rolle, melde: (satz) => melde(satz) }));
  else if (tafel.length) knoepfe.add(baueInstrument(regler, ctx, CHARON_PLAN, { geraetJetzt, spurId, rolle, melde: (satz) => melde(satz) }));

  // ── Schrittfeld und Werkzeugzeile ────────────────────────────────────────────────────────────────
  const feldPlatz = document.createElement('div');
  feldPlatz.className = 'gf-feldplatz';
  feldPlatz.dataset.werkzeug = malwerkzeug;
  wurzel.append(feldPlatz);
  const feld = erstelleSchrittfeld(feldPlatz, { art: 'acid', zeilen: [{ trackId: spurId(), name: ctx.geraet.name }],
    beiAenderung: handle, name: ctx.geraet.name });
  // Die Werkzeugzeile: links Malwerkzeug, Schrittaufnahme, Oktave und Takt, rechts bündig mit dem Feldende Vorlagen
  // als Tonbild und Füllen — alles offen, kein Menü.
  const leiste = document.createElement('div');
  leiste.className = 'gf-leiste gf-werkzeugzeile';
  wurzel.append(leiste);
  const malWahl = W.umschalter(leiste, {
    beschriftung: 'Malwerkzeug der Tonzeile', wert: malwerkzeug, klasse: 'gf-malwerkzeuge', beiWahl: (w) => waehleWerkzeug(w),
    eintraege: [
      { wert: 'stift', symbol: 'stift', beschriftung: 'Ton setzen (Klick auf eine gesetzte Note: Pause)' },
      { wert: 'halten', symbol: 'halten', beschriftung: 'Halten: den Ton davor über den Schritt ziehen' },
      { wert: 'radierer', symbol: 'radierer', beschriftung: 'Pause: den Schritt leeren' },
    ] });
  function waehleWerkzeug(w) {
    malwerkzeug = w;
    malWahl.setze(w);
    feldPlatz.dataset.werkzeug = w;
    ctx.merke({ werkzeug: w });
  }
  const aufnahmeKnopf = W.symbolKnopf(leiste, 'schrittaufnahme', 'Schrittaufnahme: Tasten schreiben Schritt für Schritt',
    'gf-aufnahme');
  aufnahmeKnopf.setAttribute('aria-pressed', 'false');
  aufnahmeKnopf.addEventListener('click', () => schalteAufnahme(!aufnahme), s);
  const okt = W.blaetterer(leiste, { symbolName: 'klaviatur', beschriftung: 'Oktave', zurueck: 'Oktave tiefer (Bild ab)',
    vor: 'Oktave höher (Bild auf)', beiRichtung: (r) => setzeOktave(oktave + r), klasse: 'gf-oktave' });
  const blaetterer = taktBlaetterer(leiste, (r) => blaettere(r));
  const rechts = document.createElement('div');
  rechts.className = 'gf-leiste-rechts';
  leiste.append(rechts);
  const vorlagenGruppe = document.createElement('div');
  vorlagenGruppe.className = 'gf-vorlagen';
  vorlagenGruppe.setAttribute('role', 'group');
  vorlagenGruppe.setAttribute('aria-label', 'Mustervorlagen');
  rechts.append(vorlagenGruppe);
  const vorlagenKnoepfe = (artInfo.vorlagen ?? []).map((v) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'gf-werkzeug gf-vorlage';
    b.dataset.vorlage = v.name;
    b.append(tonVorlageSvg(v));
    W.benenne(b, `Vorlage ${v.name}`);
    b.addEventListener('click', () => {
      if (b.getAttribute('aria-disabled') === 'true') { melde(b.dataset.grund); return; }
      vorlage(v);
    }, s);
    vorlagenGruppe.append(b);
    return { b, v };
  });
  const fuellenGruppe = document.createElement('div');
  fuellenGruppe.className = 'gf-fuellen gf-symbolgruppe';
  fuellenGruppe.setAttribute('role', 'group');
  fuellenGruppe.setAttribute('aria-label', 'Takt füllen');
  rechts.append(fuellenGruppe);
  const FUELLEN_NAMEN = { bisEnde: 'Bis zum Musterende füllen', jederZweite: 'In jeden zweiten Takt füllen' };
  const fuellenKnoepfe = [
    { ziel: 'bisEnde', b: W.symbolKnopf(fuellenGruppe, 'fuellen', FUELLEN_NAMEN.bisEnde, 'gf-fuellen-knopf') },
    { ziel: 'jederZweite', b: W.symbolKnopf(fuellenGruppe, 'jederzweite', FUELLEN_NAMEN.jederZweite, 'gf-fuellen-knopf') },
  ];
  for (const { ziel, b } of fuellenKnoepfe) {
    b.dataset.ziel = ziel;
    b.addEventListener('click', () => {
      if (b.getAttribute('aria-disabled') === 'true') { melde(b.dataset.grund); return; }
      fuellen(ziel);
    }, s);
  }
  const melde = meldezeile(wurzel);

  // ── Daten ────────────────────────────────────────────────────────────────────────────────────────
  const muster = () => musterJetzt(ort, schreibweg?.projekt?.());
  const noten = () => {
    const id = muster().id;
    const spur = spurId();
    return id && spur ? (schreibweg?.noten?.(id) ?? []).filter((x) => x.trackId === spur) : [];
  };
  const lage = (schritt) => ({ spurId: spurId(), takt, schritt, musterTakte: muster().takte, konst });
  function schreibe(r) {
    if (r?.gesperrt) { melde(r.gesperrt); return false; }
    if (!r || (!r.weg?.length && !r.setzen?.length)) return false;
    const id = muster().id;
    if (!id) { melde('Kein Muster gewählt'); return false; }
    melde(r.hinweis ?? '');
    schreibweg.aendereNoten({ ziel: { muster: id }, weg: r.weg ?? [], setzen: r.setzen ?? [] });
    zeige();
    return true;
  }
  function vorlage(v) {
    schreibe(N.vorlageAnwenden(v, { rolleZuSpur: rolleZuSpur(geraetJetzt()), musterTakte: muster().takte, notenDerSpuren: noten(),
      kennung }));
  }
  function fuellen(ziel) {
    const r = N.taktFuellen(noten(), { spurIds: [spurId()], quellTakt: takt, ziel, musterTakte: muster().takte, kennung });
    if (!r.weg.length && !r.setzen.length) { melde('Nichts zu füllen: hinter diesem Takt liegt kein Takt'); return; }
    schreibe(r);
  }
  function zeigeLeiste() {
    const gesperrt = noten().length ? N.SAETZE.nichtLeer : null;
    for (const { b, v } of vorlagenKnoepfe) W.sperre(b, gesperrt, `Vorlage ${v.name}`);
    const grund = muster().takte < 2 ? 'Das Muster hat nur einen Takt' : null;
    for (const { ziel, b } of fuellenKnoepfe) W.sperre(b, grund, FUELLEN_NAMEN[ziel]);
  }

  function zeige() {
    const m = muster();
    if (takt > m.takte) { takt = m.takte; ctx.merke({ takt }); }
    feld.zeige(N.acidZellen(noten(), { spurId: spurId(), takt, musterTakte: m.takte, konst }));
    blaetterer.zeige(takt, m.takte);
    feld.takt(takt, m.takte);
    okt.zeige(String(oktave), { amAnfang: oktave <= OKTAVE_MIN, amEnde: oktave >= OKTAVE_MAX, satz: `Oktave ${oktave}` });
    zeigeLeiste();
  }

  function blaettere(richtung, { fokusSchritt = null } = {}) {
    const neu = Math.max(1, Math.min(muster().takte, takt + richtung));
    if (neu === takt) return false;
    takt = neu;
    if (laufTakt !== null) mitziehen = false;
    ctx.merke({ takt });
    zeige();
    feld.laufpunkt(laufTakt === takt ? laufSchritt : null);
    if (fokusSchritt) feld.fokusAuf(fokusSchritt);
    return true;
  }

  function setzeOktave(o) {
    oktave = Math.max(OKTAVE_MIN, Math.min(OKTAVE_MAX, o));
    zeige();
  }

  function schalteAufnahme(an) {
    aufnahme = an;
    aufnahmeKnopf.setAttribute('aria-pressed', String(an));
    wurzel.dataset.aufnahme = an ? 'ja' : 'nein';
    melde(an ? `Schrittaufnahme: Tasten schreiben ab Schritt ${feld.fokusSchritt()}` : '');
    if (an) feld.fokus();
  }

  /** Einen Schritt weiter; am Takt­ende in den nächsten Takt, am Musterende zurück an den Anfang. */
  function weiter() {
    const schritt = feld.fokusSchritt();
    if (schritt < N.SCHRITTE_JE_TAKT) { feld.fokusAuf(schritt + 1); return; }
    if (!blaettere(1, { fokusSchritt: 1 })) {
      if (takt !== 1) blaettere(1 - takt, { fokusSchritt: 1 }); else feld.fokusAuf(1);
    }
  }

  function tonEingeben(ton, akzent) {
    const schritt = feld.fokusSchritt();
    const r = N.acidSetzeTon(noten(), { ...lage(schritt), tonhoehe: ton, akzent: akzent ? true : (aufnahme ? false : undefined), kennung });
    letzterTon = ton;
    if (r.gesperrt) { melde(r.gesperrt); return; }
    schreibe(r);
    anspielen(sende, schreibweg?.projekt?.(), spurId(), ton, akzent ? 127 : 100);
    if (aufnahme) weiter();
  }

  function handle(h) {
    const o = lage(h.schritt);
    if (h.art === 'ton') {
      // Der Klick auf eine Tonzelle wendet das gewählte Malwerkzeug an.
      const z = N.acidZellen(noten(), o)[h.schritt - 1];
      if (malwerkzeug === 'halten') schreibe(N.acidHalten(noten(), o));
      else if (malwerkzeug === 'radierer') { if (z.art !== 'pause') schreibe(N.acidPause(noten(), o)); }
      else if (z.art === 'note') schreibe(N.acidPause(noten(), o));
      else {
        schreibe(N.acidSetzeTon(noten(), { ...o, tonhoehe: letzterTon, kennung }));
        anspielen(sende, schreibweg?.projekt?.(), spurId(), letzterTon, 100);
      }
    } else if (h.art === 'tonSchritt') {
      const z = N.acidZellen(noten(), o)[h.schritt - 1];
      const ton = Math.max(konst.tonMin ?? 24, Math.min(konst.tonMax ?? 60, (z.tonhoehe ?? letzterTon) + h.delta));
      letzterTon = ton;
      schreibe(N.acidSetzeTon(noten(), { ...o, tonhoehe: ton, kennung }));
      anspielen(sende, schreibweg?.projekt?.(), spurId(), ton, 100);
    } else if (h.art === 'akzent') {
      schreibe(N.acidAkzent(noten(), o));
    } else if (h.art === 'gleiten') {
      schreibe(N.acidGleiten(noten(), o));
    } else if (h.art === 'halten') {
      schreibe(N.acidHalten(noten(), o));
      if (aufnahme) weiter();
    } else if (h.art === 'pause') {
      schreibe(N.acidPause(noten(), o));
      if (aufnahme) weiter();
    } else if (h.art === 'oktave') {
      setzeOktave(oktave + h.richtung);
    } else if (h.art === 'takt') {
      blaettere(h.richtung, { fokusSchritt: feld.fokusSchritt() });
    }
  }

  // Trackertasten im Fenster. Ein Textfeld (Zahleneingabe am Knopf, Presetname) behält seine Buchstaben.
  wurzel.addEventListener('keydown', (e) => {
    if (e.ctrlKey || e.altKey || e.metaKey || !TRACKER_TASTEN.has(e.code)) return;
    const ziel = e.target;
    if (ziel.closest?.('input, textarea, [contenteditable="true"]')) return;
    const imFeld = feld.element.contains(ziel);
    if (!imFeld && !aufnahme) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.repeat) return;
    const ton = trackerTon(e.code, oktave);
    if (ton === null) { melde(`Diese Taste liegt in Oktave ${oktave} außerhalb von C1 bis C4`); return; }
    eigeneTaste = { ton, zeit: performance.now() };
    tonEingeben(ton, e.shiftKey);
  }, s);
  // Die Maus auf der Studio-Klaviatur.
  const abKlaviatur = klaviatur?.abonniere?.(({ pitch, umschalt } = {}) => {
    if (!aufnahme || !Number.isFinite(pitch)) return;
    if (pitch === eigeneTaste.ton && performance.now() - eigeneTaste.zeit < 80) return;
    tonEingeben(pitch, Boolean(umschalt));
  });

  // Die Anzeige hört mit: die Zelle des klingenden Schritts. Gerechnet je Takt einmal, nicht je Schritt.
  let klangTakt = { takt: null, projekt: null, zellen: [] };
  function klangLauf(schritt, laufend) {
    let zelle = null;
    if (schritt !== null) {
      const m = muster();
      const t = ((Math.max(1, laufend) - 1) % m.takte) + 1;
      const p = schreibweg?.projekt?.();
      if (klangTakt.takt !== t || klangTakt.projekt !== p) {
        klangTakt = { takt: t, projekt: p, zellen: N.acidZellen(noten(), { spurId: spurId(), takt: t, musterTakte: m.takte, konst }) };
      }
      const i = schritt - 1;
      zelle = klangTakt.zellen[i] ?? null;
      if (zelle) zelle = { ...zelle, gebunden: Boolean(klangTakt.zellen[i - 1]?.gleiten) };
    }
    for (const k of knoepfe) k.laufpunkt?.(zelle);
  }

  zeige();
  const abSchreibweg = schreibweg?.abonniere?.(() => { zeige(); for (const k of knoepfe) k.aktualisiere(); });
  // Nur ein Musterwechsel zeichnet neu: Der Ort meldet auch jeden Schrittwechsel, und den Laufpunkt setzt `laufpunkt`
  // aus der Zeichenschleife.
  let ortMarke = musterMarke(ort?.aktuell?.()), ortTakt = rasterTakt(ort?.aktuell?.());
  const abOrt = ort?.abonniere?.((stand) => {
    const m = musterMarke(stand), t = rasterTakt(stand), geblaettert = t !== null && t !== ortTakt && !stand.laeuft;
    ortTakt = t;
    if (m !== ortMarke) { ortMarke = m; zeige(); }
    // Im Stand blättert das Feld mit dem Raster darüber, nicht umgekehrt.
    if (geblaettert) blaettere(t - takt);
  });

  return {
    laufpunkt(schritt, laufend) {
      klangLauf(schritt, laufend);
      if (schritt === null) { laufTakt = null; laufSchritt = null; mitziehen = true; feld.laufpunkt(null); return; }
      const m = muster();
      laufTakt = ((Math.max(1, laufend) - 1) % m.takte) + 1;
      laufSchritt = schritt;
      if (mitziehen && !aufnahme && laufTakt !== takt) { takt = laufTakt; zeige(); }
      feld.laufpunkt(laufTakt === takt ? schritt : null);
    },
    menueOffen: () => false,
    presetWerte: () => geraetWerteAus(schreibweg?.projekt?.(), geraetJetzt(), katalog),
    /** Dieselbe Front für ein anderes Gerät ihrer Art; `ctx.geraet` und `ctx.zustand` sind schon seine. */
    neuesGeraet() {
      if (aufnahme) schalteAufnahme(false);
      takt = ersterTakt(ort?.aktuell?.(), ctx.zustand.takt);
      mitziehen = true;
      laufTakt = null;
      laufSchritt = null;
      klangTakt = { takt: null, projekt: null, zellen: [] };
      melde('');
      feld.spur(spurId(), ctx.geraet.name);
      feld.laufpunkt(null);
      zeige();
      for (const k of knoepfe) k.neuesGeraet();
    },
    /** Für die Probe und die Hilfe: Schrittaufnahme an oder aus, Oktave, Malwerkzeug, der Ton unter dem Tabstopp. */
    stand: () => ({ aufnahme, oktave, schritt: feld.fokusSchritt(), takt, ton: notenName(letzterTon), werkzeug: malwerkzeug }),
    zerstoere() {
      abSchreibweg?.();
      abOrt?.();
      abKlaviatur?.();
      for (const k of knoepfe) k.zerstoere();
      feld.zerstoere();
      ac.abort();
      wurzel.remove();
    },
  };
}
