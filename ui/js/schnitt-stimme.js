// „Aglaope“: das Stimmfenster der Schnittseite.
//
// Ein schwebendes Fenster über der Fläche.
import { ruesteDrehregler } from './drehregler.js';
import { token } from './websocket.js';
import { symbol } from './symbole.js';
import { ziehe } from './ziehen.js';
import { masse } from './geraet-zeilen.js';
import { leitton, leittonBereit } from './leitton.js';
import { sichtSchub } from './sichtfenster.js';
import { liesFarben, tonUmfang, umfangMit, zeichneKlangbild, zeichneMelodie } from './schnitt-stimme-bild.js';
import { ruesteMelodieHand } from './schnitt-stimme-hand.js';
import { ZUEGE_MAX, ZUG_WEIT, andererZug, harmonieAuf, mitZug, rasteTon, sagTon, silbeBei, singtMelodie, tonPlaetze, zuegeAb, zuegeIn } from './schnitt-stimme-toene.js';
import {
  ARTEN, FARBEN, RASTER, REGLER, SKALEN, STUFEN, TRAEGER, engineWert, gleicheWahl, grundName, miniatur, presetWahl, tonName, zeigeWert,
} from './schnitt-stimme-regler.js';
import { stimmTonart, stimmTonartMerken, stimmTonartVorgabe } from './schnitt-inspektor-modell.js';
import { holeStimmstand, istGeformteDatei, originalStand, probenTakt, stimmAuftrag, stimmVorab } from './schnitt-stimme-engine.js';
import { FEIN } from './rad-regel.js';

const GEDAECHTNIS = 'hades-stimme-herkunft';
const LAGE = 'hades-stimme-lage', TONART = 'hades-stimme-tonart';
const PROBE_S = 8;
/** So viel einer langen Zeile zeigt das Bild von selbst; so weit vor einem gezogenen Ton beginnt die Hörprobe, in Sekunden. */
const SICHT_S = 12, VORLAUF_S = 0.15;
/** So lange nach einem Griff ans Bild blättert der Kopf es nicht um. */
const HAND_MS = 2500;
/** So weit reicht Strg + Z im Fenster zurück. */
const SCHRITTE_MAX = 200;
const staende = new Map();
const entwuerfe = new Map();

let haken = null;
let katalog = null;
/** Das offene Fenster oder null. */
let f = null;

const el = (art, klasse = '', text = '') => { const e = document.createElement(art); if (klasse) e.className = klasse; if (text) e.textContent = text; return e; };
const schluessel = (pfad) => String(pfad ?? '').replaceAll('\\', '/').replace(/^\/\/\?\//, '').toLowerCase();
const lies = (k) => { try { return JSON.parse(localStorage.getItem(k) ?? 'null') ?? {}; } catch { return {}; } };
const merke = (k, w) => { try { localStorage.setItem(k, JSON.stringify(w)); } catch { /* Dann gilt es nur jetzt. */ } };
const komma = (x, n = 1) => Number(x).toFixed(n).replace('.', ',').replace('-', '−');
const klemme = (x, a, b) => Math.min(b, Math.max(a, x));

/** Einmal beim Start der Seite: die Haken der Schnittfläche (siehe `schnitt.js`). */
export function ruesteStimme(anschluss) {
  haken = anschluss;
  for (const k of document.querySelectorAll('[data-stimme-oeffnen]')) k.addEventListener('click', () => (f ? schliesse() : oeffneStimme()));
}

/** Die Auswahl oder die Fläche hat sich geändert. */
export function stimmeAuffrischen() {
  const c = haken?.zustand?.().clip ?? null;
  for (const k of document.querySelectorAll('[data-stimme-oeffnen]')) k.setAttribute('aria-pressed', String(!!f));
  if (!f) return;
  const neu = kennung(c);
  if (neu !== f.kennung) clipWechsel(c); else if (!f.fragt) f.clip = arbeitsclip(c);
  zeigeFuss();
}

/** Die Zeitachse, ein Deck, der Beat oder das Studio startet: Wer das startet, will es hören, nicht die Probe im Kreis. */
export function stimmeWeicht() { if (f?.hoert) hoerenAn(false); }

const kennung = (c) => (c ? JSON.stringify([c.id, c.pfad, c.startTakt, c.laengeTakte, c.quelleStartS, c.quelleSpanneS]) : '');

/** Der Clip, wie das Fenster ihn rechnet: liegt schon ein Ergebnis darauf, dann mit Datei und Lage des Originals. */
function arbeitsclip(c) {
  const s = c && staende.get(schluessel(c.pfad));
  if (!s) return c && { ...c, datei: c.pfad, basis: null, geformt: null };
  const v = s.vonS;
  return {
    ...c, datei: c.pfad, pfad: s.original, geformt: s, basis: originalStand(c.quellstand, s), quelleStartS: c.quelleStartS + v,
    quelleBeiTakt: (t) => c.quelleBeiTakt(t) + v, taktBeiQuelle: (q) => c.taktBeiQuelle(q - v),
  };
}

async function frageStand(pfad) {
  const k = schluessel(pfad);
  let s = await holeStimmstand(pfad, token());
  if (!s) { const alt = lies(GEDAECHTNIS)[k]; if (alt?.basis?.pfad) s = { wahl: alt.wahl, original: alt.basis.pfad, vonS: Number(alt.vonS) || 0, dateiS: Number(alt.basis.dauerS) || null }; }
  if (!staende.has(k)) staende.set(k, s);
}

/** Die Tonart, in der die Stimme singt: von Hand, sonst die des Stücks, sonst die aus der gesungenen Zeile. */
const tonart = () => stimmTonart({ wahl: f.wahl, stueck: f.stueckTonart, erkannt: f.erkannt });

/** Von Hand gewählt, gilt sie für jede Stimme dieses Stücks, auch nach dem Schließen. */
function tonartGewaehlt() { merkeTonart(); geaendert(); }
function merkeTonart() {
  const { projekt } = haken.zustand();
  if (projekt) merke(TONART, stimmTonartMerken(lies(TONART), projekt, f.wahl));
}

/** Wahl für die Engine: mit Tempo, Taktlage und den gezogenen Tönen des Clips, gezählt ab der Stelle `vonS` der Quelle. */
function fuerEngine(vonS, bisS = Infinity) {
  const c = f.clip, takt = c.taktBeiQuelle(vonS), je = c.quelleBeiTakt(takt + 1) - c.quelleBeiTakt(takt), t = tonart(), { zuege, ...wahl } = f.wahl;
  const hier = zuegeAb(Number.isFinite(bisS) ? zuegeIn(zuege, vonS, bisS) : zuege, vonS);
  return { ...wahl, grundton: t?.grundton ?? null, skala: t?.skala ?? null, bpm: je > 0 ? 240 / je : 120, takt, ...(hier.length ? { zuege: hier } : {}) };
}

async function leseMelodie() {
  const c = f.clip, lauf = ++f.leseLauf, ich = f;
  f.linie = null; f.erkannt = null; f.nach = null; f.klangVorher = null; f.nachBild = null; f.auskunft = null; f.toene = []; f.sicht = f.umfang = null;
  if (!c) { zeichne(); zeigeTonart(); return; }
  melde('Melodie wird gelesen …');
  try {
    const e = await stimmAuftrag({ umfang: 'lesen', pfad: c.pfad, vonS: c.quelleStartS, bisS: c.quelleStartS + c.quelleSpanneS, wahl: { grundton: null } },
      { token: token(), gilt: () => f === ich && f.leseLauf === lauf });
    if (!e || f !== ich || f.leseLauf !== lauf) return;
    f.linie = e.befund.linie;
    f.toene = e.befund.toene ?? [];
    f.erkannt = { grundton: e.befund.grundton, skala: e.befund.skala };
    f.befund = e.befund;
    f.klangVorher = e.befund.klangbild;
    f.stueckTonart ??= haken.zustand().tonart();
    // Hinhören, wo gesungen wird: kurz vor der ersten Silbe.
    if (!f.hoerGesetzt) { const i = f.linie.vorher.findIndex((t) => t > 0); setzeStelle(i > 0 ? i * f.linie.schrittS - 0.25 : 0); }
    f.sicht = f.umfang = null;
    const n = e.befund;
    f.auskunft = n.stimmhaft < 0.03 ? ['Hier singt kaum jemand: Tonfang und Harmonien brauchen eine einzelne Stimme.', 'achtung']
      : [`${tonName(n.tiefsterTon, n.grundton, n.skala)} bis ${tonName(n.hoechsterTon, n.grundton, n.skala)} · ${f.toene.length || n.silben} Silben · klingt nach ${grundName(n.grundton, n.skala)} ${SKALEN.find((s) => s[0] === n.skala)?.[1] ?? ''}`, ''];
    melde(...f.auskunft);
    zeigeTonart(); zeichne();
    if (istVorgabe() && !f.hoert) stimmVorab({ pfad: c.pfad, ...hoerBereich() }, token()); else f.takt.jetzt();
  } catch (e) { if (f === ich) melde(e.message, 'fehler'); }
}

/** Ab wo man hört. */
function setzeStelle(s) {
  const spanne = f.clip?.quelleSpanneS ?? 0, neu = Math.max(0, Math.min(s, Math.max(0, spanne - PROBE_S)));
  if (neu === f.hoerVonS) return;
  f.hoerVonS = neu; f.probe = null; f.nach = null; f.abS = null;
}

/** Nichts eingestellt und in diesem Clip kein Ton gezogen: Die Stimme bliebe das Original. */
const istVorgabe = () => gleicheWahl(f.wahl, katalog.vorgaben) && !(f.clip && zuegeIn(f.wahl.zuege, f.clip.quelleStartS, f.clip.quelleStartS + f.clip.quelleSpanneS).length);

/** Das Stück der Quelle, das man hört. */
function hoerBereich() {
  const vonS = f.clip.quelleStartS + f.hoerVonS;
  return { vonS, bisS: vonS + Math.min(PROBE_S, f.clip.quelleSpanneS - f.hoerVonS) };
}

/** Woran man zwei Hörproben unterscheidet. */
const probenKennung = () => { if (!f?.clip) return ''; const b = hoerBereich(); return JSON.stringify([f.clip.pfad, b, fuerEngine(b.vonS, b.bisS)]); };

/**
 * Wer dreht, will es hören: Klingt noch nichts, beginnt die Hörprobe. Wer selbst angehalten hat, dreht still weiter, und
 * laufende Musik behält den Ausgang.
 */
function klingeMit() {
  if (f.seite === 'original') { f.seite = 'geformt'; zeigeFuss(); }
  if (f.hoert || f.still || !f.clip || f.formt || haken.zustand().musikLaeuft) return;
  f.hoert = true; zeigeFuss();
}

/**
 * Die Hand zieht: Bild und Zahl folgen sofort, der Klang mit jeder Hörprobe, die fertig wird. Neben laufender Musik rechnet erst
 * das Loslassen: Zu hören wäre keine, und die Kerne gehören dem Ton.
 */
function imZug() { klingeMit(); zeichneBald(); if (f.hoert || !haken.zustand().musikLaeuft) f.takt.zug(); }

/** Eine Einstellung steht: Regler, Bild und Hörprobe sofort. */
function geaendert() {
  merkeSchritt();
  klingeMit();
  // Bei einem langen Clip dreht man, bevor die Melodie gelesen ist.
  f.stueckTonart ??= haken.zustand().tonart();
  zeigeWahl(); zeichne(); zeigeFuss();
  f.takt.jetzt();
  // Dieselbe Einstellung wie eben: Die Probe steht schon.
  if (f.hoert && f.seite !== 'original' && !f.takt.unterwegs) { if (f.klang?.pfad !== f.probe?.pfad) spiele(); else f.abS = null; }
}

/** Die Hörprobe zu dem, was gerade eingestellt ist. Wahr, wenn sie steht. */
async function rechneProbe(gilt) {
  const c = f.clip, ich = f, gut = () => f === ich && gilt();
  if (!c || f.formt) { f.nach = null; f.nachBild = null; return false; }
  const relS = f.hoerVonS, b = hoerBereich();
  try {
    const e = await stimmAuftrag({ umfang: 'probe', pfad: c.pfad, ...b, wahl: fuerEngine(b.vonS, b.bisS) }, { token: token(), gilt: gut, fortschritt: (a) => { f.anteil = a; zeigeBalken(); } });
    if (!e || !gut()) return false;
    f.nach = { vonS: relS, werte: e.befund.linie.nachher, schrittS: e.befund.linie.schrittS };
    f.nachBild = e.befund.klangbild?.nachher ?? null;
    f.probe = { pfad: e.quelle, dauerS: e.fensterS };
    if (f.auskunft) melde(...f.auskunft);
    if (f.hoert && f.seite !== 'original') spiele();
    return true;
  } catch (e) {
    if (gut()) { f.probe = null; f.nach = null; f.nachBild = null; melde(e.message, 'fehler'); }
    return false;
  } finally { if (gut()) { f.anteil = null; zeigeBalken(); zeichneBald(); } }
}

// ── Vorhören ────────────────────────────────────────────────────────────────────────────────────────

/**
 * Spielt die gewählte Seite. Klingt schon dasselbe Stück, geht es an derselben Stelle weiter. Ein eben gezogener Ton (`abS`,
 * Sekunden ab der Hörstelle) kommt sofort dran, danach läuft die Probe von dort im Kreis.
 */
function spiele() {
  const c = f.clip;
  if (!c) return;
  const original = f.seite === 'original', b = hoerBereich();
  if (!original && !f.probe) { if (!f.takt.unterwegs) f.takt.jetzt(); return; }
  const alt = f.klang?.relS === f.hoerVonS ? f.klang : null, ganz = original ? b.bisS - b.vonS : f.probe.dauerS;
  const ab = klemme(f.abS ?? alt?.ab ?? 0, 0, Math.max(0, ganz - 0.1)), q = { pfad: original ? c.pfad : f.probe.pfad, vonS: (original ? b.vonS : 0) + ab, dauerS: ganz - ab };
  const weiter = f.abS === null && !!alt && Math.abs(alt.dauerS - q.dauerS) < 0.02;
  const r = haken.vorhoeren(q, original ? 'Stimme, Original' : 'Stimme, geformt', weiter);
  if (r?.grund) {
    // Meist wartet nur die vorige noch auf ihre Antwort, das sind Millisekunden.
    const { beschäftigt, stopOffen } = haken.vorhoerBild();
    clearTimeout(f.wiederUhr); f.wiederUhr = setTimeout(() => { if (f?.hoert) spiele(); }, beschäftigt || stopOffen ? 16 : 160);
    return;
  }
  f.abS = null;
  f.klang = { pfad: q.pfad, relS: f.hoerVonS, ab, dauerS: q.dauerS, spielte: false, ...(weiter ? { stelle: alt.stelle, um: alt.um, s: alt.s } : {}) };
  laufbild();
}

function hoerenAn(an) {
  if (f.hoert === an) return;
  f.hoert = an;
  clearTimeout(f.wiederUhr);
  if (an) { f.still = false; spiele(); } else { f.klang = null; haken.stoppen(); zeichne(); }
  zeigeFuss();
}

/** Die Taste und die Leertaste. Wer selbst anhält, will auch beim Drehen Ruhe. */
function hoerTaste() { hoerenAn(!f.hoert); f.still = !f.hoert; }

/** Der Kopf, solange die Probe klingt; am Ende beginnt sie von vorn. Zwischen zwei Fassungen läuft er weiter wie der Ton. */
function laufbild() {
  if (!f || f.laeuft) return;
  f.laeuft = true;
  const bild = () => {
    if (!f) return;
    if (!f.hoert || !f.klang) { f.laeuft = false; zeichne(); return; }
    const b = haken.vorhoerBild(), k = f.klang, jetzt = performance.now();
    // Am Ende gibt die Engine den Ausgang von selbst frei: Meist kommt gleich „gestoppt“, mit der Stelle am Schluss.
    const zuEnde = b.phase === 'fertig' || (b.phase === 'gestoppt' && b.frames > 0 && b.position >= b.frames);
    if (b.phase === 'spielt') {
      const s = b.abtastrate > 0 ? b.position / b.abtastrate : 0;
      if (!k.spielte || k.gemeldet !== s) { k.gemeldet = k.stelle = s; k.um = jetzt; }
      k.spielte = true;
    } else if (zuEnde) { f.klang = null; spiele(); }
    else if (b.phase === 'fehler' || (k.spielte && ['ersetzt', 'unklar', 'gestoppt'].includes(b.phase))) {
      if (b.phase === 'fehler') melde(b.text, 'fehler');
      f.hoert = f.laeuft = false; f.klang = null; zeigeFuss(); zeichne(); return;
    }
    if (k.um !== undefined) { k.s = Math.min(k.dauerS, k.stelle + (jetzt - k.um) / 1000); blaettere(k.relS + k.ab + k.s); }
    if (k.um !== undefined || f.malen) zeichne();
    f.laufId = requestAnimationFrame(bild);
  };
  f.laufId = requestAnimationFrame(bild);
}

// ── Gezogene Töne ───────────────────────────────────────────────────────────────────────────────────

/** Die Hörprobe singt als Nächstes diesen Ton. Liegt er nicht ganz im Hörfenster, zieht es hin. */
function hoereTon(t) {
  if (t.vonS < f.hoerVonS || t.bisS > f.hoerVonS + PROBE_S) { setzeStelle(t.vonS - 0.5); f.hoerGesetzt = true; }
  f.abS = Math.max(0, t.vonS - VORLAUF_S - f.hoerVonS);
}

function setzeZuege(liste) { if (liste.length) f.wahl.zuege = liste; else delete f.wahl.zuege; }

/** Ob ein Griff kurz antönt: nicht, wenn er selbst angehalten hat, und nie in ein laufendes Stück. */
const toentAn = () => !f.still && (f.hoert || !haken.zustand().musikLaeuft);

/** Die Hand hält einen Ton: Er rastet, klingt sofort kurz an, und die Stimme singt ihn, sobald sie gerechnet ist. */
function zieheTon(nr, roh, frei) {
  if (f.griffIn !== f.kennung) return; // Der Clip hat mitten im Zug gewechselt.
  // Der nächste Leiterton liegt höchstens anderthalb daneben: Auch gerastet bleibt der Ton, wo die Engine ihn noch singt.
  const t = tonBild().plaetze[nr], gesungen = t.ton + f.wahl.tonhoehe, weit = frei ? ZUG_WEIT : ZUG_WEIT - 1.5, ziel = rasteTon(klemme(roh, gesungen - weit, gesungen + weit), frei, tonart());
  f.greift ??= { zuege: f.wahl.zuege ?? [], ohne: t.ohne, umfang: f.umfang };
  if (ziel === f.greift.ziel) return;
  // Wo er ohne die Hand klänge, braucht es keinen Zug.
  const zuege = mitZug(f.greift.zuege, t, f.clip.quelleStartS, Math.abs(ziel - f.greift.ohne) < 0.005 ? null : ziel - f.wahl.tonhoehe - t.ton);
  if (zuege.length > ZUEGE_MAX) { melde(`Mehr als ${ZUEGE_MAX} gezogene Töne trägt eine Stimme nicht`, 'achtung'); return; }
  setzeZuege(zuege);
  f.greift.umfang = umfangMit(f.greift.umfang, ziel); // Am Rand schiebt der Ton die Skala vor sich her.
  f.greift.ziel = ziel; f.hand = { nr, wort: sagTon(ziel, tonart()) };
  if (toentAn()) leitton(ziel);
  hoereTon(t);
  imZug();
}
const handLos = () => { f.greift = f.hand = null; geaendert(); };

function zurueckTon(nr) {
  const t = tonBild().plaetze[nr];
  if (!t.gezogen) return;
  setzeZuege(mitZug(f.wahl.zuege, t, f.clip.quelleStartS));
  hoereTon(t);
  geaendert();
}

// ── Zurück und vor ──────────────────────────────────────────────────────────────────────────────────

/** Jede fertige Einstellung ist ein Schritt, solange die Stimme noch nicht auf dem Clip liegt; danach gehört Strg + Z der Fläche. */
function merkeSchritt() {
  const neu = JSON.stringify(f.wahl);
  if (neu === f.steht) return;
  f.zurueck.push(f.steht); f.vor = []; f.steht = neu;
  if (f.zurueck.length > SCHRITTE_MAX) f.zurueck.shift();
}
function vonVorn() { f.steht = JSON.stringify(f.wahl); f.zurueck = []; f.vor = []; }

const entwurfNr = (c) => `${c.id}|${schluessel(c.datei)}`;
const zuegeText = (wahl) => JSON.stringify(wahl?.zuege ?? []);

/** Beim Verlassen eines Clips. */
function hebeAuf() {
  if (!f.clip) return;
  merkeSchritt();
  const text = zuegeText(f.wahl), nr = entwurfNr(f.clip);
  if (text === f.geerbt) return;
  f.eigner = f.clip.id;
  if (text === zuegeText(f.clip.geformt?.wahl)) entwuerfe.delete(nr); else entwuerfe.set(nr, { steht: f.steht, zurueck: f.zurueck, vor: f.vor });
}

/**
 * Mitten im Zug und beim Formen tut sie nichts.
 */
function schritt(vor) {
  if (f.greift || f.formt) return true;
  const [von, nach] = vor ? [f.vor, f.zurueck] : [f.zurueck, f.vor];
  if (!von.length) return nach.length > 0;
  const alt = f.wahl;
  nach.push(f.steht); f.steht = von.pop(); f.wahl = JSON.parse(f.steht);
  if (alt.grundton !== f.wahl.grundton || alt.skala !== f.wahl.skala) merkeTonart();
  const z = f.clip && andererZug(alt.zuege, f.wahl.zuege), hier = z && zuegeIn([z], f.clip.quelleStartS, f.clip.quelleStartS + f.clip.quelleSpanneS).length;
  if (hier) hoereTon(zuegeAb([z], f.clip.quelleStartS)[0]);
  geaendert();
  return true;
}

// ── Auf den Clip ────────────────────────────────────────────────────────────────────────────────────

async function forme(alsSpur) {
  const c = f.clip, ich = f;
  if (!c || f.formt) return;
  f.takt.verwirf(); f.anteil = null;
  const lauf = f.formt = { anteil: 0 }, wahl = structuredClone(f.wahl), bisS = c.quelleStartS + c.quelleSpanneS;
  hoerenAn(false);
  melde(alsSpur ? 'Neue Spur wird gesungen …' : 'Der Clip wird geformt …'); zeigeFuss();
  try {
    const e = await stimmAuftrag({ umfang: 'fertig', pfad: c.pfad, vonS: c.quelleStartS, bisS, wahl: fuerEngine(c.quelleStartS), tonartFrei: wahl.grundton === null },
      { token: token(), gilt: () => f === ich && f.formt === lauf, fortschritt: (a) => { lauf.anteil = a; zeigeBalken(); } });
    if (!e || f !== ich) return;
    const stand = c.basis ?? c.quellstand;
    // Erst merken, dann legen: Das Legen frischt dieses Fenster auf. Neben die Datei hat die Engine dasselbe schon gelegt.
    staende.set(schluessel(e.quelle), { wahl, original: c.pfad, vonS: Number(e.material?.vonS) || 0, dateiS: Number(e.material?.dateiS) || bisS });
    f.formt = null; f.behalten = { wahl, linie: f.linie, toene: f.toene, sicht: f.sicht, erkannt: f.erkannt, befund: f.befund, klangVorher: f.klangVorher, nachBild: e.befund.klangbild?.nachher ?? null, hoerVonS: f.hoerVonS,
      nach: { vonS: 0, werte: e.befund.linie.nachher, schrittS: e.befund.linie.schrittS } };
    const klage = alsSpur ? haken.neueSpur(c.id, e, stand) : haken.wechsle(c.id, e, stand);
    if (klage) { f.behalten = null; melde(klage, 'fehler'); return; }
    const hier = f.clip?.id === c.id;
    if (alsSpur || !hier) f.behalten = null;
    if (alsSpur && hier) vonVorn();
    melde(alsSpur ? 'Liegt als neue Spur unter dem Original · Strg + Z nimmt sie zurück' : 'Liegt auf dem Clip · Strg + Z holt das Original zurück', 'gut');
  } catch (e) { if (f === ich) melde(e.message, 'fehler'); } finally {
    if (f === ich) { if (f.formt === lauf) f.formt = null; zeigeFuss(); zeichne(); }
  }
}

// ── Fenster ─────────────────────────────────────────────────────────────────────────────────────────

/** Öffnet das Fenster für den gewählten Clip. */
export async function oeffneStimme() {
  if (f || !haken) return;
  if (!katalog) {
    try {
      const r = await fetch(`/stimme-katalog?token=${encodeURIComponent(token())}`, { cache: 'no-store' });
      if (!r.ok) throw Error();
      katalog = await r.json();
    } catch { haken.hinweis('Das Stimmwerkzeug antwortet nicht. Läuft DJ HADES?'); return; }
    if (f) return;
  }
  f = { wahl: structuredClone(katalog.vorgaben), seite: 'geformt', hoert: false, still: false, anteil: null, leseLauf: 0, takt: probenTakt({ rechne: rechneProbe, kennung: probenKennung }), hoerVonS: 0, abS: null, toene: [], sicht: null, sichtUm: 0, umfang: null, unter: -1, hand: null, greift: null,
    ruhig: matchMedia('(prefers-reduced-motion: reduce)').matches, knoepfe: new Map(), felder: [], ac: new AbortController() };
  vonVorn();
  baue();
  document.body.append(f.fenster);
  f.farben = liesFarben(f.fenster);
  setzeLage(lies(LAGE));
  const s = { signal: f.ac.signal };
  window.addEventListener('resize', () => { setzeLage(f.lage); zeichne(); }, s);
  f.fenster.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); schliesse(); } else if (e.key === ' ' && !e.target.closest('button, select, input:not([type="range"])')) { e.preventDefault(); e.stopPropagation(); if (!e.repeat) hoerTaste(); }
    else if ((e.ctrlKey || e.metaKey) && !e.altKey && /^[zy]$/i.test(e.key) && schritt(e.shiftKey || /y/i.test(e.key))) { e.preventDefault(); e.stopPropagation(); }
    // Die Kürzel der Fläche (S, Entf, 1 bis 5) gelten hier nicht; Rückgängig und Vor nur, solange hier noch nichts eingestellt ist.
    if (!(e.ctrlKey || e.metaKey)) e.stopPropagation();
  }, s);
  // Nach einem Mausklick bekommt das Fenster den Fokus: Sonst drückte die Leertaste den Knopf noch einmal, oder die Schnittseite
  // holte ihn auf ihren Clip, und sie startete die Zeitachse.
  f.fenster.addEventListener('click', (e) => { if (e.detail > 0 && e.target.closest('button')) f?.fenster.focus({ preventScroll: true }); }, s);
  const beobachter = new MutationObserver(() => { f.farben = liesFarben(f.fenster); zeichne(); });
  beobachter.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });
  f.ac.signal.addEventListener('abort', () => beobachter.disconnect());
  f.oeffner = document.activeElement;
  f.fenster.focus({ preventScroll: true });
  clipWechsel(haken.zustand().clip);
  stimmeAuffrischen();
}

export function schliesse() {
  if (!f) return;
  hebeAuf();
  const alt = f;
  if (alt.hoert) haken.stoppen();
  alt.takt.verwirf(); clearTimeout(alt.wiederUhr); cancelAnimationFrame(alt.laufId); cancelAnimationFrame(alt.bildId);
  alt.ac.abort(); alt.zugLoesen(); for (const k of alt.knoepfe.values()) k.zerstoere();
  f = null;
  alt.fenster.remove();
  if (alt.oeffner?.isConnected) alt.oeffner.focus({ preventScroll: true });
  stimmeAuffrischen();
}

function setzeLage(l) {
  const r = f.fenster.getBoundingClientRect(), B = innerWidth, H = innerHeight;
  const x = Number.isFinite(l?.x) ? l.x : (B - r.width) / 2, y = Number.isFinite(l?.y) ? l.y : 96;
  f.lage = { x: Math.max(8, Math.min(x, B - r.width - 8)), y: Math.max(8, Math.min(y, H - r.height - 8)) };
  f.fenster.style.left = `${Math.round(f.lage.x)}px`; f.fenster.style.top = `${Math.round(f.lage.y)}px`;
}

function clipWechsel(c) {
  hebeAuf();
  const vorher = f.clip, nr = f.kennung = kennung(c), ich = f;
  if (f.hoert) hoerenAn(false);
  f.takt.verwirf(); f.probe = null; f.anteil = null;
  f.titel.hadesName = !!c; f.titel.textContent = c?.name ?? 'Kein Clip gewählt'; f.titel.title = c?.name ?? '';
  // Eine geformte Datei: erst ihre Einstellung, sonst formte man das Ergebnis noch einmal.
  f.fragt = !!c && istGeformteDatei(c.pfad) && !staende.has(schluessel(c.pfad));
  if (f.fragt) { f.clip = null; frageStand(c.pfad).then(() => { if (f === ich && f.kennung === nr) { clipWechsel(haken.zustand().clip); zeigeFuss(); } }); return; }
  f.clip = arbeitsclip(c);
  const b = f.behalten; f.behalten = null;
  if (b) { // Gerade selbst gelegt: Regler, Melodie und Bild bleiben stehen.
    Object.assign(f, { geerbt: null, linie: b.linie, toene: b.toene, sicht: b.sicht, erkannt: b.erkannt, befund: b.befund, klangVorher: b.klangVorher, nachBild: b.nachBild, hoerVonS: b.hoerVonS, nach: b.nach });
    vonVorn(); zeigeWahl(); zeigeTonart(); zeichne();
    return;
  }
  const hier = f.clip && entwurfNr(f.clip), da = entwuerfe.get(hier), selbst = !!vorher && hier === entwurfNr(vorher);
  // Derselbe Clip, nur verschoben oder beschnitten: Alles bleibt, auch was Strg + Z zurücknimmt.
  if (!selbst) {
    if (da) Object.assign(f, da, { wahl: JSON.parse(da.steht) });
    // Ohne eigene Einstellung wandert die gezeigte mit: Eine Kette von Clips bekommt dieselbe Stimme.
    else if (f.clip?.geformt) f.wahl = presetWahl(katalog.vorgaben, { werte: f.clip.geformt.wahl });
    // Gezogene Töne gehören der Aufnahme: In einer anderen träfen sie irgendetwas.
    else if (f.clip && f.quelle !== schluessel(f.clip.pfad)) delete f.wahl.zuege;
    f.geerbt = da || f.clip?.geformt || f.eigner === f.clip?.id ? null : zuegeText(f.wahl);
  }
  if (f.clip) f.quelle = schluessel(f.clip.pfad);
  const z = haken.zustand();
  Object.assign(f.wahl, stimmTonartVorgabe({ wahl: f.wahl, geformt: !!f.clip?.geformt, projekt: z.projekt, gemerkt: lies(TONART) }));
  f.stueckTonart = z.tonart();
  f.hoerGesetzt = false; f.hoerVonS = 0; f.abS = null; f.greift = f.hand = null;
  if (da || selbst) merkeSchritt(); else vonVorn();
  zeigeWahl();
  leseMelodie();
}

function melde(text, art = '') {
  if (!f || (f.stand.textContent === text && f.stand.dataset.art === art)) return;
  f.stand.textContent = text; f.stand.dataset.art = art;
}

/** Ein Drehregler aus der Tafel. */
function knopf(id, rang = '') {
  const p = REGLER[id], s = el('div', 'agl-knopf');
  if (rang) s.dataset.rang = rang;
  s.title = p.satz;
  const dreh = el('div', 'dreh'), feld = el('input');
  feld.type = 'range'; feld.setAttribute('aria-label', p.name);
  dreh.append(feld, el('span', 'zeiger'));
  const name = el('span', 'agl-knopf-name', p.name);
  name.setAttribute('aria-hidden', 'true');
  s.append(dreh, name);
  f.knoepfe.set(id, ruesteDrehregler(feld, {
    parameter: p, wert: zeigeWert(id, f.wahl[id]), farbe: 'signal',
    beiZug: (w) => { f.wahl[id] = engineWert(id, w); imZug(); },
    beiEnde: (w) => { f.wahl[id] = engineWert(id, w); geaendert(); },
  }));
  return s;
}

/** Ein Feld der Platte: `felder` sind die Einstellungen, die es trägt; weicht eine vom Original ab, wird sein Name hell. */
function gruppe(kennung, titel, felder, ...inhalt) {
  const g = el('section', 'agl-feld'), innen = el('div', 'agl-feld-innen');
  g.dataset.feld = kennung; g.setAttribute('aria-label', titel);
  innen.append(...inhalt); g.append(el('h3', 'agl-feld-name', titel), innen);
  f.felder.push({ element: g, felder });
  return g;
}

function auswahl(name, eintraege, beiWahl) {
  const h = el('label', 'agl-wahl'), s = el('select');
  s.setAttribute('aria-label', name); h.title = name;
  for (const [w, t] of eintraege) { const o = el('option', '', t); o.value = String(w); s.append(o); }
  s.addEventListener('change', () => beiWahl(s.value));
  h.append(s);
  return { element: h, feld: s };
}

function segmente(name, eintraege, beiWahl) {
  const g = el('div', 'agl-segmente');
  g.setAttribute('role', 'group'); g.setAttribute('aria-label', name);
  for (const [w, t, sym] of eintraege) {
    const b = el('button', 'agl-segment'); b.type = 'button'; b.dataset.wert = w; b.title = t;
    if (sym) b.append(symbol(sym, 16));
    b.append(el('span', '', t));
    b.addEventListener('click', () => beiWahl(w));
    g.append(b);
  }
  return g;
}

const zeigeSegment = (g, wert) => { for (const b of g.children) b.setAttribute('aria-pressed', String(b.dataset.wert === String(wert))); };

function presetKachel(p) {
  const b = el('button', 'agl-preset'); b.type = 'button'; b.dataset.preset = p.kennung; b.title = p.satz;
  const w = presetWahl(katalog.vorgaben, p), NS = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('viewBox', '0 0 56 20'); svg.setAttribute('aria-hidden', 'true');
  for (const t of miniatur(w)) {
    const d = document.createElementNS(NS, 'path');
    d.setAttribute('d', t.d); d.setAttribute('stroke-width', String(t.breite)); d.setAttribute('opacity', String(t.deckt));
    if (t.strichel) d.setAttribute('stroke-dasharray', t.strichel);
    svg.append(d);
  }
  b.append(svg, el('span', 'agl-preset-name', p.name));
  b.addEventListener('click', () => {
    f.wahl = presetWahl(katalog.vorgaben, p, f.wahl);
    f.still = false; // Ein Preset will gehört werden, auch nach dem Anhalten.
    geaendert();
  });
  return b;
}

function baue() {
  const w = f.fenster = el('section', 'agl');
  w.setAttribute('role', 'dialog'); w.setAttribute('aria-modal', 'false'); w.setAttribute('aria-label', 'Aglaope, Stimme formen'); w.tabIndex = -1;

  // Kopf
  const kopf = el('header', 'agl-kopf'), griff = f.griff = el('div', 'agl-griff'), schild = el('span', 'agl-schild');
  griff.tabIndex = 0; griff.setAttribute('aria-label', 'Aglaope verschieben (Pfeiltasten)');
  schild.textContent = 'Aglaope';
  f.titel = el('span', 'agl-titel');
  griff.append(schild, f.titel);
  f.ab = segmente('Was die Hörprobe spielt', [['original', 'Original'], ['geformt', 'Geformt']], (s) => { f.seite = s; zeigeFuss(); if (f.hoert) spiele(); else hoerenAn(true); });
  const zu = el('button', 'agl-zu'); zu.type = 'button'; zu.title = 'Schließen (Escape)'; zu.setAttribute('aria-label', 'Aglaope schließen'); zu.append(symbol('x', 16));
  zu.addEventListener('click', schliesse);
  kopf.append(griff, f.ab, zu);
  f.zugLoesen = ziehe(griff, {
    schwelle: 3, schritt: 16, fein: 4, lies: () => ({ ...f.lage }), bewege: (a, dx, dy) => ({ x: a.x + dx, y: a.y + dy }),
    vorschau: (l) => setzeLage(l), ablegen: (l) => { setzeLage(l); merke(LAGE, f.lage); },
  });

  // Presets
  const presets = f.presets = el('div', 'agl-presets');
  presets.setAttribute('role', 'group'); presets.setAttribute('aria-label', 'Stimmen');
  presets.append(...katalog.presets.map(presetKachel));

  // Bilder
  const bilder = el('div', 'agl-bilder');
  const klang = f.klangbild = el('canvas', 'agl-klangbild'), melodie = f.melodie = el('canvas', 'agl-melodie');
  klang.setAttribute('role', 'img'); klang.setAttribute('aria-label', 'Klangbild der Stimme vor und nach dem Formen'); klang.title = 'Ziehen: waagerecht die Kehle, senkrecht der Glanz · Doppelklick stellt zurück';
  melodie.setAttribute('role', 'img'); melodie.setAttribute('aria-label', 'Gesungene Töne vor und nach dem Formen'); melodie.title = 'Ton ziehen: höher oder tiefer, mit Alt frei, mit Umschalt fein · Doppelklick stellt ihn zurück · Klick: Hörprobe ab hier · Rad: näher heran';
  bilder.append(klang, melodie);
  for (const b of [klang, melodie]) masse(b, () => { if (f) zeichneBald(); });
  ruesteKlanggriff(klang);
  ruesteMelodieHand(melodie, {
    bereit: () => !!f.clip && !f.formt, lage: () => f.lageMelodie, tonBei: (x, y) => (singtMelodie(f.wahl) ? silbeBei(f.lageMelodie, tonBild().plaetze, x, y) : -1), ziel: (nr) => tonBild().plaetze[nr]?.ziel,
    unter: (nr) => { f.unter = nr; zeichneBald(); },
    fasse: (nr) => {
      f.griffIn = f.kennung;
      if (toentAn()) leittonBereit();
      // Liegt der Ton außerhalb des Hörfensters, untersucht die Engine sein Stück schon, während die Hand noch zögert.
      const t = f.toene[nr], c = f.clip, von = klemme(t.vonS - 0.5, 0, Math.max(0, c.quelleSpanneS - PROBE_S));
      if (t.vonS < f.hoerVonS || t.bisS > f.hoerVonS + PROBE_S) stimmVorab({ pfad: c.pfad, vonS: c.quelleStartS + von, bisS: c.quelleStartS + Math.min(c.quelleSpanneS, von + PROBE_S) }, token());
    },
    ziehe: zieheTon, los: () => { if (f.greift) handLos(); }, verwirf: () => { if (f.greift) { setzeZuege(f.greift.zuege); handLos(); } }, zurueck: zurueckTon,
    // Das Hörfenster ist acht Sekunden breit: Am Ende eines Clips und in jedem kürzeren beginnt die Probe mitten darin.
    stelle: (s) => { setzeStelle(s); f.abS = Math.max(0, s - f.hoerVonS); f.hoerGesetzt = true; zeichneBald(); },
    // Der Klick heißt „ab hier“: von vorn, auch an derselben Stelle.
    stelleLos: () => { f.klang = null; if (f.hoert) spiele(); f.takt.jetzt(); zeichne(); zeigeFuss(); },
    sicht: sichtJetzt, rahmen: () => ({ von: 0, bis: f.clip.quelleSpanneS }), zeige: (s) => { f.sicht = s; f.sichtUm = performance.now(); zeichneBald(); },
  }, f.ac.signal);

  // Felder
  f.grund = auswahl('Grundton', [['', 'Auto'], ...Array.from({ length: 12 }, (_, i) => [i, grundName(i)])], (x) => { f.wahl.skala = x === '' ? null : tonart()?.skala ?? 'moll'; f.wahl.grundton = x === '' ? null : Number(x); tonartGewaehlt(); });
  f.skala = auswahl('Leiter', SKALEN.map(([k, n]) => [k, n]), (x) => { f.wahl.grundton ??= tonart()?.grundton ?? 0; f.wahl.skala = x; tonartGewaehlt(); });
  const tonartFelder = el('div', 'agl-stapel'); tonartFelder.append(f.grund.element, f.skala.element);

  f.harmonien = [0, 1, 2, 3].map((i) => {
    const a = auswahl(`Harmonie ${i + 1}`, STUFEN, (x) => { f.wahl.harmonien[i] = { stufen: Number(x), pegelDb: f.wahl.harmonien[i].pegelDb || (Number(x) ? -5 : 0) }; geaendert(); });
    a.element.classList.add('agl-harmonie'); a.element.dataset.nr = String(i + 1);
    const pegel = el('input', 'agl-harmonie-pegel');
    pegel.type = 'range'; pegel.min = '-24'; pegel.max = '6'; pegel.step = '1'; pegel.setAttribute('aria-label', `Pegel der Harmonie ${i + 1}`);
    pegel.addEventListener('input', () => { f.wahl.harmonien[i].pegelDb = Number(pegel.value); pegel.title = `${komma(pegel.value, 0)} dB`; imZug(); });
    pegel.addEventListener('change', () => geaendert());
    a.element.append(pegel);
    return { ...a, pegel };
  });
  const chor = el('div', 'agl-harmonien'); chor.append(...f.harmonien.map((h) => h.element));

  f.art = segmente('Art der Stimme', ARTEN, (x) => { f.wahl.art = x; geaendert(); });
  f.art.classList.add('agl-arten');
  f.traeger = segmente('Töne des Vocoders', TRAEGER, (x) => { f.wahl.traeger = x; geaendert(); });
  const kunst = el('div', 'agl-stapel'); kunst.append(f.art, f.traeger);

  f.schritte = el('div', 'agl-schritte'); f.schritte.setAttribute('role', 'group'); f.schritte.setAttribute('aria-label', 'Taktschnipsel, sechzehn Schritte');
  let malt = null;
  for (let i = 0; i < 16; i++) {
    const b = el('button', 'agl-schritt'); b.type = 'button'; b.dataset.nr = String(i); b.setAttribute('aria-label', `Schritt ${i + 1}`);
    b.addEventListener('pointerdown', (e) => { if (e.button) return; malt = !f.wahl.schnipsel[i]; f.wahl.schnipsel[i] = malt; zeigeWahl(); b.releasePointerCapture?.(e.pointerId); });
    b.addEventListener('pointerenter', (e) => { if (malt === null || !(e.buttons & 1)) return; f.wahl.schnipsel[i] = malt; zeigeWahl(); });
    b.addEventListener('keydown', (e) => { if (e.key !== 'Enter' && e.key !== ' ') return; e.preventDefault(); f.wahl.schnipsel[i] = !f.wahl.schnipsel[i]; geaendert(); });
    f.schritte.append(b);
  }
  window.addEventListener('pointerup', () => { if (malt === null) return; malt = null; geaendert(); }, { signal: f.ac.signal });
  f.raster = auswahl('Raster der Schnipsel', RASTER, (x) => { f.wahl.schnipselRaster = Number(x); geaendert(); });
  f.silbe = el('button', 'agl-schalter', 'Silbe'); f.silbe.type = 'button'; f.silbe.title = 'Den Schnipsel auf den Anfang der nächsten Silbe setzen';
  f.silbe.addEventListener('click', () => { f.wahl.schnipselSilbe = !f.wahl.schnipselSilbe; geaendert(); });
  const hack = el('div', 'agl-stapel agl-hack'), hackZeile = el('div', 'agl-zeile'); hackZeile.append(f.raster.element, f.silbe); hack.append(f.schritte, hackZeile);

  f.farbe = auswahl('Durch welches Gerät die Stimme spricht', FARBEN, (x) => { f.wahl.farbe = x; geaendert(); });
  f.farbe.element.classList.add('agl-farbwahl');
  // Alles liegt offen auf einer Platte: Tonhöhe und Klang, Stimmen und Raum, Kunst und Takt.
  const platte = el('div', 'agl-platte');
  platte.append(
    gruppe('ton', 'Ton', ['tonfang', 'tonhoehe', 'vibrato', 'zittern'], knopf('tonfang', 'haupt'), tonartFelder, knopf('tonhoehe'), knopf('vibrato'), knopf('zittern')),
    gruppe('klang', 'Klang', ['kehle', 'hoehen', 'waerme', 'rauheit', 'atemDb', 'zischbremse', 'farbe'], knopf('kehle', 'haupt'), knopf('hoehen'), knopf('waerme'), knopf('rauheit'), knopf('atemDb'), knopf('zischbremse'), f.farbe.element),
    gruppe('harmonien', 'Harmonien', ['harmonien', 'dopplung'], chor, knopf('dopplung'), knopf('breite')),
    gruppe('raum', 'Raum', ['sog', 'doppler'], knopf('sog'), knopf('sogTakte'), knopf('doppler'), knopf('dopplerTakte')),
    gruppe('aus', 'Ausgang', ['mischung', 'pegelDb'], knopf('mischung'), knopf('pegelDb')),
    gruppe('kunst', 'Kunststimme', ['art'], kunst, knopf('artAnteil')),
    gruppe('takt', 'Schnipsel', ['schnipsel'], hack, knopf('schnipselTor'), knopf('schnipselTreppe')),
  );

  // Fuß
  const fuss = el('footer', 'agl-fuss');
  f.hoeren = el('button', 'agl-hoeren'); f.hoeren.type = 'button';
  f.hoeren.addEventListener('click', hoerTaste);
  const mitte = el('div', 'agl-mitte');
  f.stand = el('span', 'agl-stand'); f.stand.setAttribute('role', 'status');
  f.balken = el('progress', 'agl-balken'); f.balken.max = 1; f.balken.setAttribute('aria-label', 'Fortschritt');
  mitte.append(f.stand, f.balken);
  f.null = el('button', 'agl-tat'); f.null.type = 'button'; f.null.title = 'Alles auf Anfang, auch die gezogenen Töne'; f.null.setAttribute('aria-label', f.null.title); f.null.append(symbol('zurueck', 16));
  f.null.addEventListener('click', () => { f.wahl = presetWahl(katalog.vorgaben, null, { ...f.wahl, zuege: null }); merkeSchritt(); f.nach = null; f.nachBild = null; hoerenAn(false); f.probe = null; f.takt.verwirf(); f.anteil = null; zeigeWahl(); zeigeFuss(); zeichne(); });
  f.spur = el('button', 'agl-tat'); f.spur.type = 'button'; f.spur.title = 'Das Ergebnis als neue Spur unter die vorhandenen legen'; f.spur.append(symbol('plus', 16), 'Als neue Spur');
  f.spur.addEventListener('click', () => forme(true));
  f.legen = el('button', 'agl-tat agl-legen'); f.legen.type = 'button';
  f.legen.addEventListener('click', () => { if (f.formt) { f.formt = null; melde('Abgebrochen'); zeigeFuss(); } else forme(false); });
  fuss.append(f.hoeren, mitte, f.null, f.spur, f.legen);
  w.append(kopf, presets, bilder, platte, fuss);
}

/** Greifen im Klangbild: waagerecht wandern die Formanten (Kehle), senkrecht hebt sich der Glanz. */
function ruesteKlanggriff(c) {
  let start = null;
  c.addEventListener('pointerdown', (e) => { if (e.button) return; start = { x: e.clientX, y: e.clientY, k: f.wahl.kehle, h: f.wahl.hoehen, weg: false }; c.setPointerCapture(e.pointerId); });
  c.addEventListener('pointermove', (e) => {
    if (!start) return;
    // Der Punkt bleibt unter der Hand: eine Oktave ist im Bild so breit wie auf der Achse.
    const r = c.getBoundingClientRect(), oktave = (r.width - 20) / Math.log2(150), fein = e.shiftKey ? FEIN : 1;
    const k = Math.round(Math.max(-12, Math.min(12, start.k + ((e.clientX - start.x) / oktave) * 12 * fein)) * 2) / 2;
    const h = Math.round(Math.max(-1, Math.min(1, start.h - ((e.clientY - start.y) / 26) * fein)) * 20) / 20;
    if (k === f.wahl.kehle && h === f.wahl.hoehen) return;
    start.weg = true; f.wahl.kehle = k; f.wahl.hoehen = h;
    f.knoepfe.get('kehle').setze(k); f.knoepfe.get('hoehen').setze(h * 100);
    imZug();
  });
  const los = () => { const s = start; start = null; if (s?.weg) geaendert(); };
  c.addEventListener('pointerup', los); c.addEventListener('lostpointercapture', los);
  c.addEventListener('dblclick', () => { f.wahl.kehle = 0; f.wahl.hoehen = 0; geaendert(); });
}

// ── Zeigen ──────────────────────────────────────────────────────────────────────────────────────────

function zeigeTonart() {
  const frei = f.stueckTonart ?? f.erkannt, skala = tonart()?.skala ?? 'moll';
  [...f.grund.feld.options].forEach((o, i) => { const w = i ? grundName(i - 1, skala) : frei ? `${grundName(frei.grundton, frei.skala)} (${f.stueckTonart ? 'Stück' : 'Auto'})` : 'Auto'; if (o.textContent !== w) o.textContent = w; });
  f.grund.feld.value = String(f.wahl.grundton ?? '');
  f.skala.feld.value = skala;
}

function zeigeWahl() {
  const w = f.wahl;
  for (const [id, k] of f.knoepfe) k.setze(zeigeWert(id, w[id]));
  f.harmonien.forEach((h, i) => { const x = w.harmonien[i]; h.feld.value = String(x.stufen); h.pegel.value = String(x.pegelDb); h.pegel.disabled = !x.stufen; h.pegel.title = `${komma(x.pegelDb, 0)} dB`; h.element.dataset.an = String(!!x.stufen); });
  f.farbe.feld.value = w.farbe ?? 'klar'; f.farbe.element.dataset.an = String((w.farbe ?? 'klar') !== 'klar');
  f.knoepfe.get('sogTakte').sperre(w.sog > 0 ? null : 'Erst den Sog aufdrehen');
  f.knoepfe.get('dopplerTakte').sperre(w.doppler > 0 ? null : 'Erst den Vorbeiflug aufdrehen');
  zeigeSegment(f.art, w.art); zeigeSegment(f.traeger, w.traeger);
  // Nur der Vocoder spielt Töne. Ohne ihn steht die Reihe nicht da; ihr Platz bleibt frei, damit nichts springt.
  f.traeger.style.visibility = w.art === 'vocoder' ? '' : 'hidden';
  f.knoepfe.get('artAnteil').sperre(w.art === 'gesang' ? 'Erst eine Kunststimme wählen' : null);
  for (const b of f.schritte.children) b.setAttribute('aria-pressed', String(w.schnipsel[Number(b.dataset.nr)] === true));
  f.raster.feld.value = String(w.schnipselRaster);
  f.silbe.setAttribute('aria-pressed', String(w.schnipselSilbe));
  for (const b of f.presets.children) b.setAttribute('aria-pressed', String(gleicheWahl(presetWahl(katalog.vorgaben, katalog.presets.find((p) => p.kennung === b.dataset.preset)), w)));
  for (const x of f.felder) x.element.dataset.an = String(x.felder.some((k) => JSON.stringify(k === 'harmonien' ? w[k].map((h) => h.stufen) : w[k]) !== JSON.stringify(k === 'harmonien' ? [0, 0, 0, 0] : katalog.vorgaben[k])));
  zeigeTonart();
}

function zeigeBalken() {
  const a = f.formt ? f.formt.anteil : f.anteil;
  f.balken.hidden = a === null;
  if (a !== null) f.balken.value = a;
}

function zeigeFuss() {
  if (!f) return;
  const c = f.clip, leer = !c || istVorgabe();
  zeigeSegment(f.ab, f.seite);
  f.hoeren.replaceChildren(symbol(f.hoert ? 'halt' : 'spiel', 16));
  f.hoeren.title = f.hoert ? 'Anhalten (Leertaste)' : 'Vorhören (Leertaste)'; f.hoeren.setAttribute('aria-label', f.hoeren.title);
  f.hoeren.disabled = !c; f.hoeren.setAttribute('aria-pressed', String(f.hoert));
  f.spur.disabled = leer || !!f.formt || haken.zustand().spurenFrei < 1;
  f.legen.disabled = !f.formt && leer; f.legen.dataset.formt = String(!!f.formt);
  f.legen.replaceChildren(symbol(f.formt ? 'x' : 'stimme', 16), f.formt ? 'Abbrechen' : 'Auf den Clip legen');
  zeigeBalken();
}

/** Im nächsten Bild; läuft der Kopf, malt er es mit. */
function zeichneBald() {
  if (f.laeuft) { f.malen = true; return; }
  if (f.bildId) return;
  f.bildId = requestAnimationFrame(() => { if (f) { f.bildId = 0; zeichne(); } });
}

/** Der gezeigte Teil der Zeile: bis zwölf Sekunden alles, sonst zwölf um die Hörstelle, bis das Rad etwas anderes will. */
function sichtJetzt() {
  const r = { von: 0, bis: f.clip?.quelleSpanneS ?? 1 };
  if (!f.sicht || f.sicht.bis > r.bis + 1e-6) f.sicht = r.bis <= SICHT_S ? r : sichtSchub({ von: 0, bis: SICHT_S }, f.hoerVonS - 1, r);
  return f.sicht;
}

function blaettere(s) {
  const v = sichtJetzt(), weit = v.bis - v.von;
  if (f.greift || performance.now() - f.sichtUm < HAND_MS || (s >= v.von && s <= v.bis - 0.02 * weit) || weit >= f.clip.quelleSpanneS - 1e-6) return;
  f.sicht = sichtSchub(v, s - 0.08 * weit - v.von, { von: 0, bis: f.clip.quelleSpanneS });
}

/** Wo jeder Ton klingt und die Harmonien daneben; neu gerechnet nur, wenn sich daran etwas geändert hat. */
function tonBild() {
  const t = tonart(), w = f.wahl, abS = f.clip?.quelleStartS ?? 0;
  const stand = [f.toene, w.zuege, w.tonfang, w.tonhoehe, w.art, w.artAnteil, t?.grundton, t?.skala, abS, ...w.harmonien.flatMap((h) => [h.stufen, h.pegelDb])];
  if (f.tonBild && stand.every((x, i) => x === f.tonBild.stand[i])) return f.tonBild;
  const plaetze = tonPlaetze(f.toene, w, t, abS);
  const harmonien = w.harmonien.filter((h) => h.stufen).map((h) => ({ deckt: klemme(0.5 + h.pegelDb / 50, 0.2, 0.6), toene: plaetze.map((p) => harmonieAuf(p, h.stufen, w, t)) }));
  return (f.tonBild = { stand, plaetze, harmonien });
}

/** Der Tonumfang zum gezeigten Teil. In der Hand steht er still, bis der Ton an den Rand kommt; er gleitet, ein Sprung risse alle Töne mit. */
function umfangJetzt({ plaetze, harmonien }, v) {
  const drin = plaetze.map((p) => p.bisS > v.von && p.vonS < v.bis), alt = f.umfang;
  if (alt && !f.greift && !drin.includes(true)) return alt;
  const soll = f.greift?.umfang ?? tonUmfang(plaetze.filter((_, i) => drin[i]), harmonien.map((h) => ({ toene: h.toene.filter((_, i) => drin[i]) })), f.linie?.vorher);
  if (!alt || f.ruhig || Math.abs(soll.tief - alt.tief) + Math.abs(soll.hoch - alt.hoch) < 0.05) return (f.umfang = soll);
  zeichneBald();
  return (f.umfang = { tief: alt.tief + 0.3 * (soll.tief - alt.tief), hoch: alt.hoch + 0.3 * (soll.hoch - alt.hoch) });
}

function zeichne() {
  if (!f?.farben) return;
  f.malen = false;
  const c = f.clip, l = f.linie, dauerS = c?.quelleSpanneS ?? 1, sicht = sichtJetzt(), toene = tonBild();
  const takte = [];
  if (c) for (let t = Math.ceil(c.taktBeiQuelle(c.quelleStartS + sicht.von) - 1e-6), n = 0; t <= c.taktBeiQuelle(c.quelleStartS + sicht.bis) && n < 200; t++, n++) takte.push({ s: c.quelleBeiTakt(t) - c.quelleStartS, nr: t + 1 });
  const kopfS = f.klang?.s === undefined ? NaN : f.klang.relS + f.klang.ab + f.klang.s;
  // Klingt das Original, treten die Balken zurück: Zu hören ist die gemessene Linie.
  const original = f.seite === 'original' && f.hoert;
  f.lageMelodie = zeichneMelodie(f.melodie, { ...toene, dauerS, sicht, umfang: umfangJetzt(toene, sicht), singt: singtMelodie(f.wahl) && !original, vorher: l?.vorher, pegel: l?.pegel, schrittS: l?.schrittS ?? 0.02,
    nach: original ? null : f.nach, hoerVonS: f.hoerVonS, hoerS: c ? Math.min(PROBE_S, dauerS) : 0, kopfS, startS: f.hoert || f.abS === null ? NaN : f.hoerVonS + f.abS, tonart: tonart(), kunst: f.wahl.art, takte, unter: f.unter, hand: f.hand }, f.farben);
  zeichneKlangbild(f.klangbild, { bild: f.klangVorher ? { ...f.klangVorher, nachher: f.nachBild } : null, kehle: f.wahl.kehle, glanz: f.wahl.hoehen, zeigeNach: !original && !istVorgabe() }, f.farben);
}
