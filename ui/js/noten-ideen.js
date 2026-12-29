// Der Reiter „Ideen“ des Studio-Docks: Tonkreis, Akkordspeicher, Arpeggio und Umwandeln.
//
// Links wählt man die Tonart des Stücks (sie gilt für alle Werkzeuge, `tonart.js`), daneben liegen acht Akkorde, die dazu passen.
import { dockReiterAnmelden } from './seq-dock-register.js';
import { ruesteDrehregler } from './drehregler.js';
import { adresseVonSpur } from './geraet-regler.js';
import { geraeteArt, werkPreset } from './geraet-katalog.js';
import { tickVon } from './geraet-noten.js';
import { STIMMEN, chorNoten, chorsatz } from './chorsatz.js';
import { akkordKlassen, akkordLesen, akkordTauschen, akkordToene, anklang, eingefroreneSpuren, erstelleGedaechtnis, gewaehlterAkkord, gleicherAkkord, liegtUeber, mitspieler, tonstimmen } from './harmonie.js';
import { erstelleHoerVersatz } from './hoer-uhr.js';
import { familieVonPreset } from './klang-liste.js';
import { baueAufbauflaeche, beiAufbauWunsch } from './noten-aufbau.js';
import { erstelleMalspur, erstelleNotenbild } from './noten-bild.js';
import { klaviaturBild, notenZeichen, schlagBild } from './noten-bilder.js';
import { baueDateizeile, tonUmfang } from './noten-datei.js';
import { erstelleHoerer } from './noten-hoerer.js';
import { EIN_ANSCHLAG, silbeVon, silbenReihe } from './noten-silbe.js';
import { FORMEN, MALVORLAGEN, RATEN, TAKT, alsNoten, arpeggio, rateTicks, umwandeln, verteilt } from './noten-rechnen.js';
import { SCHLAGFIGUREN, SCHLAGSPALTEN, dreheReihe, reiheDerNoten, schlagSpalte, schlagTon, wuerfleSchlag } from './noten-schlag.js';
import { baueTonkreis } from './noten-tonkreis.js';
import { familieVon } from './seq-fahrt-modell.js';
import { erstelleRadweg, stelltMitRad } from './rad-regel.js';
import { schlagWort } from './schlag-name.js';
import { bpmVon } from './muster-tempo.js';
import { wuerfleLinie } from './spielhilfe-wuerfel.js';
import { symbol } from './symbole.js';
import { LEITERN, akkordName, geltendeTonart, inTonart, istEinstimmig, istSchlagspur, klasse, stueckTonart, stufenName, tonName, tonhoeheName, tonartBeobachten,
  tonartName, tonartPruefen, tonartVon, tonartWaehlen } from './tonart.js';
import { trommelSymbol } from './trommel-symbole.js';

const MERK = 'hades-ideen', VIERTEL = 960;
/** So stark singen die Stimmen des Chorsatzes neben einer gesungenen Zeile: Sie führt, sonst wäre schon der Sopran lauter als sie. */
const NEBEN_GESANG = 0.6;
/** Die acht Plätze: oben die Folge, mit der die meisten Stücke auskommen, unten der Rest der Leiter und der Vorhalt. */
const SPEICHER_VORGABE = Object.freeze([[0, 3], [5, 3], [2, 3], [6, 3], [3, 3], [4, 3], [1, 3], [0, 4]].map(([stufe, art]) => Object.freeze({ stufe, art })));
/** Akkordfolgen als Plätze des Speichers (ab 0). */
const FOLGEN = Object.freeze([[0, 1, 2, 3], [0, 3, 1, 3], [0, 0, 1, 3], [0, 4, 1, 5], [0, 2, 3, 1], [0, 1, 4, 3], [0, 0, 0, 1], [0, 6, 0, 3]]);
const ARTEN = Object.freeze([[3, 'Dreiklang'], [8, 'Dur'], [7, 'Septime'], [9, 'None'], [4, 'Vorhalt'], [5, 'Quinte']]);
/** Raten samt Triolen, wie sie im Feld stehen: `Rate` oder `Rate + T`. */
const RATENWAHL = Object.freeze(RATEN.flatMap((x) => (x.id === 32 ? [[`${x.id}`, x.name]] : [[`${x.id}`, x.name], [`${x.id}T`, `${x.name} T`]])));
const WANDEL = Object.freeze([
  ['links', 'Früher', 'ein Sechzehntel nach links, vorn hinaus kommt hinten wieder herein'], ['rechts', 'Später', 'ein Sechzehntel nach rechts'],
  ['spiegeln', 'Spiegeln', 'hoch wird tief, in der Tonart'], ['rueckwaerts', 'Rückwärts', 'das Ende zuerst'],
  ['stufehoch', 'Stufe +', 'jede Note eine Stufe höher in der Tonart'], ['stufetief', 'Stufe −', 'jede Note eine Stufe tiefer in der Tonart'],
  ['oktavehoch', 'Oktave +', 'eine Oktave höher'], ['oktavetief', 'Oktave −', 'eine Oktave tiefer'],
  ['doppelt', 'Doppelt', 'doppelt so schnell, dafür zweimal'], ['halb', 'Halb', 'halb so schnell'],
  ['dichter', 'Dichter', 'füllt die größten Lücken mit leisen Durchgangstönen'], ['duenner', 'Dünner', 'nimmt die schwächsten Noten heraus'],
]);
/** Diese Umwandlungen ändern Tonhöhen; ein Schlag hat keine. */
const TONWANDEL = new Set(['spiegeln', 'stufehoch', 'stufetief', 'oktavehoch', 'oktavetief']);
/** Mehr Zeilen zeigt das Bild einer Schlagspur nur, wenn sie alle zum selben Gerät gehören. */
const ZEILEN_MAX = 12;
/** Linie und Datei folgen nicht der Akkordfolge: Die eine würfelt aus der ganzen Leiter, die andere bringt ihre Noten mit. Ihre Griffe stehen an der Stelle der Malspur. */
const REITERFORMEN = Object.freeze(FORMEN.flatMap((f) => (f.id === 'zufall' ? [f, Object.freeze({ id: 'linie', name: 'Linie', hinweis: 'gewürfelte Säurelinie aus der Tonart, mit Akzenten, Gleiten und Oktavsprüngen' })] : [f])).concat(Object.freeze({ id: 'chorsatz', name: 'Chorsatz', hinweis: 'vier Stimmen wie ein Chor: Was bleiben kann, bleibt liegen, der Rest geht kleine Schritte', poly: true }), Object.freeze({ id: 'datei', name: 'Datei', hinweis: 'Noten aus einer MIDI-Datei, auch hierher gezogen' })));
/** Formen, bei denen ein zweiter Klick neu würfelt. */
const WUERFELT = new Set(['zufall', 'linie']);
const ANTEILE = Object.freeze(['dichte', 'akzente', 'gleiten', 'spruenge']);
const SCHLOESSER = Object.freeze([['rhythmus', 'Rhythmus'], ['toene', 'Töne'], ['betonung', 'Betonung']]);
const VORGABE = Object.freeze({ dichte: 70, akzente: 25, gleiten: 20, spruenge: 15, form: 'auf', oktaven: 2, rate: 16, triole: false, dauer: 60, schwung: 0, lage: 0, fuehren: true, saat: 1, malung: MALVORLAGEN[0].reihe, takte: 4, modus: 'ersetzen', hoeren: true });

/** Wo eine Spur spielt: ein Bass in einer Oktave ab Ton 36, alles andere in zweien ab 48. */
const TIEF = Object.freeze({ ab: 36, oktaven: 1 }), HOCH = Object.freeze({ ab: 48, oktaven: 2 }), CHOR = Object.freeze({ ...HOCH });
/** Der Grundton eines Basses liegt tiefer als ein Lauf: ab E1, so tief wie die Bassfiguren der Geräte. */
const GRUND_AB = 28;
/** Womit ein Bass beginnt: ein Ton, neben der Kick. */
const BASSVORGABE = Object.freeze({ form: 'grund', malung: MALVORLAGEN.find((v) => v.id === 'rollend').reihe });
/**
 * Die Spiellage einer Spur. Bei einem Gerät entscheidet sein Klang: „Rollbass“ auf dem Wellentafel-Synth spielt tief, ein
 * „Lead“ auf dem Bassgerät hoch. Vorhandene Noten zählen nicht mit, eine einzelne tiefe zöge den ganzen Lauf hinunter.
 */
export function spielLage(spur, katalog = null, geraet = null) {
  const art = geraet ? geraeteArt(katalog, geraet.art) : null, k = geraet?.preset?.kennung;
  const f = art ? familieVonPreset(katalog, art, werkPreset(art, k) ?? { name: k ?? geraet.name }) : familieVon(spur);
  return f === 'bass' || f === 'acid' ? TIEF : f === 'stimme' ? CHOR : HOCH;
}

const lies = () => { try { const m = JSON.parse(localStorage.getItem(MERK) ?? '{}'); return m && typeof m === 'object' ? m : {}; } catch { return {}; } };
const wert = (x) => (typeof x === 'function' ? x() : x);
const reihePruefen = (r, sonst) => (Array.isArray(r) && r.length >= 3 && r.length <= 32 && r.every((v) => Number.isInteger(v) && v >= 0 && v <= 127) ? r : sonst);
const platzPruefen = (p, i) => (Array.isArray(p?.toene) && p.toene.length && p.toene.every((t) => Number.isInteger(t) && t >= 0 && t <= 127) ? { toene: p.toene.slice(0, 8) }
  : Number.isInteger(p?.stufe) && ARTEN.some(([a]) => a === p.art) ? { stufe: ((p.stufe % 7) + 7) % 7, art: p.art } : { ...SPEICHER_VORGABE[i] });

function bauen(ziel, studio) {
  const neu = (tag, klasseName, ...kinder) => { const e = document.createElement(tag); if (klasseName) e.className = klasseName; e.append(...kinder); return e; };
  const taste = (klasseName, titel, inhalt, tat) => {
    const b = neu('button', `nt-taste ${klasseName}`, ...[inhalt].flat()); b.type = 'button'; b.title = titel; b.setAttribute('aria-label', titel.split(':')[0]); b.addEventListener('click', tat); return b;
  };
  const wort = (t, k = 'nt-wort') => neu('span', k, t);
  const m = lies(), s = { ...VORGABE, ...m, malung: reihePruefen(m.malung, VORGABE.malung) };
  // Auf Schlagspuren hat das Werkzeug seine eigene Reihe: Eine Hatfigur baut den Lauf des Basses nicht um.
  const sw = { malung: reihePruefen(m.schlag?.malung, [...SCHLAGFIGUREN[0].reihe]), rate: RATEN.some((r) => r.id === m.schlag?.rate) ? m.schlag.rate : 16, triole: m.schlag?.triole === true, schwung: 0, saat: 1 };
  let schlagend = false, zeilen = [], spalte = 0, aufbauAn = false, ablaufMarke = '';
  const werk = () => (schlagend ? sw : s);
  s.fuehren = true;
  const formOder = (f, sonst) => (f !== 'datei' && REITERFORMEN.some((x) => x.id === f) ? f : sonst);
  s.form = formOder(s.form, VORGABE.form);
  /** Form und Rhythmus gehören zur Lage: Der Bass bleibt bei seinem Grundton, der Lead bei seinem Lauf, der Chor bei seinem Satz, und der geht von sich aus durch das ganze Muster. */
  const jeLage = { hoch: { form: s.form, malung: s.malung, takte: s.takte }, chor: { form: formOder(m.chor?.form, 'chorsatz'), malung: reihePruefen(m.chor?.malung, VORGABE.malung), takte: [1, 2, 4, 8, 16].includes(m.chor?.takte) ? m.chor.takte : 0 }, tief: { form: formOder(m.bass?.form, BASSVORGABE.form), malung: reihePruefen(m.bass?.malung, BASSVORGABE.malung) } };
  let seite = 'hoch';
  for (const k of ANTEILE) if (!(s[k] >= 0 && s[k] <= 100)) s[k] = VORGABE[k];
  if (!RATEN.some((r) => r.id === s.rate)) s.rate = 16;
  let speicher = SPEICHER_VORGABE.map((p) => ({ ...p })), stelle = 0, stelleTick = 0, raster = '', platz = 0, folgeNr = 0;
  /** Die Akkorde der Leiste, was davon im Stück gelesen ist, und die gewählten Stellen: Ein Akkord liegt oft über mehrere Takte. */
  let akkorde = [], ausStueck = [], strecke = [0, 0], eng = false, gezielt = false, stelleZeichen = '';
  /** Was man je Stelle gewählt hat (Muster und Tick → Akkord), was getauscht ist, und je Muster, ob der Bass liegen bleibt. */
  const wuensche = new Map(), gedaechtnis = erstelleGedaechtnis(), bassHaelt = new Map();
  /** Das gelesene Stück; der Tausch, den man gerade hört; die Kachel, auf der die Taste liegt; der letzte Tausch, solange er dasteht. */
  let lesung = { stimmen: [], toene: [], spuren: [], stand: null, gefroren: [] }, probe = null, gedrueckt = -1, getauscht = null;
  /** Steht im Bild das Stück statt eines Vorschlags? Und auf welcher Kachel ruht der Zeiger. */
  let tauschSicht = false, schau = -1;
  /** Mit Umschalt gilt der Tausch in jedem Takt, der den Akkord der gewählten Stelle trägt. */
  let ueberall = false;
  /**
   * Achtmal Es statt Gm, und aus den Noten liest man B-Dur: Die Kacheln wären unter der Hand andere Akkorde. Bis jemand eine wählt,
   * bleibt darum diese; der Knopf „Erkannt“ nennt die andere.
   */
  let tauschTonart = null;
  /** Gilt der Vorschlag? Erst nach der ersten Berührung klingt er und lässt sich übernehmen. */
  let gilt = false, sicht = false, stimme = 0, abTakt = 1;
  let projekt = null, spur = null, musterId = null, ort = {}, tonart = { grundton: 9, leiter: 'moll' }, vorschlag = null, zweiter = null, gewichte = null, neuNoten = [], projektId = null;
  let sicherUhr = 0, sicherOffen = null, latenz = 30, klang = '';
  /** Der Probelauf im Stand: seit wann er spielt (0 heißt keiner), ab welchem Tick des Bereichs, und ob er zum Vergleich spielt, was der Vorschlag ersetzen würde. */
  let laufAb = 0, laufVon = 0, laufUhr = 0, laufAlt = false, altImLauf = false, vorher = [], bleibend = [];
  /** Der Chorsatz auf Probe im laufenden Muster: Muster und Spur, die Noten davor (`alt`), der Satz und was davon gerade dasteht (`da`). `lief`: Klang es im letzten Bild? */
  let aufProbe = null, lief = false, haltUhr = 0;
  /** Was beim Würfeln stehen bleibt, und die Linie, aus der es kommt: die, die beim Zuschließen dastand. */
  let sperren = {}, basis = [], linienNoten = [];
  /** Der Chorsatz: welcher der besten Sätze, was zuletzt gerechnet ist, die schweigenden Stimmen fürs Bild, der Rhythmus der Spur; je Spur, wer singt und ob der Rhythmus frei ist. */
  let chorArt = 0, chorMerk = { saetze: [[]] }, chorStill = [], chorGriffe = null, ruheUhr = 0;
  const chorAn = new Map(), chorFrei = new Set();
  /** Lage und Umfang gehören zur Spur, alles andere gilt für das Werkzeug. Die ältesten Spuren fallen heraus. */
  const lagen = new Map(Array.isArray(m.lagen) ? m.lagen.filter((x) => Array.isArray(x) && x.length === 3 && Number.isInteger(x[1]) && Number.isInteger(x[2])).map(([k, l, o]) => [String(k), [Math.max(-3, Math.min(3, l)), Math.max(1, Math.min(4, o))]]) : []);
  let spiel = HOCH, umfang = [0, 127], dateiSatz = '';
  const spurSchluessel = () => `${projekt?.id ?? ''}/${spur?.id ?? ''}`;

  const weg = () => wert(studio.schreibweg), ortJetzt = () => (typeof studio.ort?.aktuell === 'function' ? studio.ort.aktuell() : wert(studio.ort)?.aktuell?.()) ?? {};
  const hoerer = erstelleHoerer((b) => studio.sende(b), { latenzMs: () => latenz });
  const merke = () => { if (s.form !== 'datei') jeLage[seite].form = s.form; jeLage[seite].malung = s.malung; jeLage[seite === 'chor' ? 'chor' : 'hoch'].takte = s.takte;
    try { const { rate, triole, dauer, schwung, modus, hoeren, dichte, akzente, gleiten, spruenge } = s; localStorage.setItem(MERK, JSON.stringify({ ...jeLage.hoch, bass: jeLage.tief, chor: jeLage.chor, rate, triole, dauer, schwung, modus, hoeren, dichte, akzente, gleiten, spruenge, aufbau: aufbauAn, schlag: { malung: sw.malung, rate: sw.rate, triole: sw.triole }, lagen: [...lagen].slice(-64).map(([k, [l, o]]) => [k, l, o]) })); } catch {  } };

  // ── Aufbau ──────────────────────────────────────────────────────────────────────────────────────────────────────────
  const wurzel = neu('div', 'nt'); ziel.append(wurzel);
  const kreis = baueTonkreis({ waehle: (g) => setzeTonart({ ...tonart, grundton: g }) });
  /** Ein Auswahlfeld: `liste` sind Paare aus Wert und Wort. */
  const wahl = (name, titel, liste, tat) => {
    const f = neu('select', 'nt-wahl'); f.setAttribute('aria-label', name); f.title = titel;
    f.append(...liste.map(([w, t]) => { const o = neu('option', '', t); o.value = String(w); return o; }));
    f.addEventListener('change', () => tat(f.value)); return f;
  };
  const leiterWahl = wahl('Leiter', 'Leiter: gilt für alle Werkzeuge des Stücks', LEITERN.map((l) => [l.id, l.name]), (id) => setzeTonart({ ...tonart, leiter: id }));
  const vorschlagTaste = taste('nt-klein nt-vorschlag', 'Erkannt: Tonart aus den Noten des Stücks übernehmen', symbol('noten', 14), () => vorschlag && setzeTonart(vorschlag));
  const spalteTon = neu('section', 'nt-ton-spalte', kreis.wurzel, neu('div', 'nt-zeile', leiterWahl, vorschlagTaste)); spalteTon.setAttribute('aria-label', 'Tonart');

  const kacheln = neu('div', 'nt-kacheln'), radweg = erstelleRadweg();
  const kachelListe = Array.from({ length: 8 }, (_, i) => {
    const b = taste('nt-kachel', `Akkord ${i + 1}`, '', (e) => tippe(i, e.shiftKey));
    b.addEventListener('pointerdown', (e) => { if (e.button === 0 && tauscht()) { ueberall = e.shiftKey === true; gedrueckt = i; hoereTausch(i); } });
    b.addEventListener('pointerenter', (e) => { if (!tauscht()) return; ueberall = e.shiftKey === true; if (gedrueckt >= 0 && e.buttons & 1) hoereTausch(i); else schaue(i); });
    b.addEventListener('focus', () => { if (tauscht()) schaue(i); });
    b.addEventListener('wheel', (e) => { if (!stelltMitRad(e)) return; e.preventDefault(); const n = radweg(e, b); if (n) stufeSetzen(i, Math.sign(n)); }, { passive: false });
    b.addEventListener('keydown', (e) => { if (e.key === 'ArrowUp' || e.key === 'ArrowDown') { e.preventDefault(); e.stopPropagation(); stufeSetzen(i, e.key === 'ArrowUp' ? 1 : -1); } });
    kacheln.append(b); return b;
  });
  // Wer mit gedrückter Taste über die Kacheln fährt, hört jede; die, auf der er loslässt, gilt. Auf derselben meldet es schon der Klick.
  kacheln.addEventListener('pointerup', (e) => { const i = kachelListe.findIndex((b) => b.contains(e.target)); if (gedrueckt >= 0 && i >= 0 && i !== gedrueckt) { gedrueckt = -1; ueberall = e.shiftKey === true; nimmTausch(i); } });
  kacheln.addEventListener('pointerleave', () => { if (schau < 0) return; schau = -1; ueberall = false; if (tauscht()) { sagStand(); zeigeStimmen(); zeichne(); } });
  const losgelassen = () => { gedrueckt = -1; };
  // Umschalt drücken oder loslassen, während der Zeiger auf einer Kachel ruht: Leiste, Satz und Bild folgen sofort.
  const umschalt = (e) => { if (e.key !== 'Shift' || schau < 0 || ueberall === (e.type === 'keydown') || !tauscht()) return; ueberall = !ueberall; schaue(schau); };
  window.addEventListener('pointerup', losgelassen); window.addEventListener('pointercancel', losgelassen); window.addEventListener('keydown', umschalt); window.addEventListener('keyup', umschalt);
  const artWahl = wahl('Klang des gewählten Akkords', 'Klang des gewählten Akkords', [...ARTEN, ['', 'eigene Töne']], (a) => a && artSetzen(Number(a)));
  const bassSchloss = taste('nt-schloss', 'Bass festhalten: Er bleibt beim Tauschen liegen', [symbol('schloss', 13), wort('Bass', 'nt-schlosswort')], () => { bassHaelt.set(musterId, !haelt()); satz.dataset.art = ''; rechne(); });
  const herein = taste('nt-herein', 'Akkord aus den gewählten Noten: legt sie auf die gewählte Kachel, sonst auf die letzte', notenZeichen('herein', 15), ausNoten);
  const spalteAkkord = neu('section', 'nt-akkord-spalte', kacheln, neu('div', 'nt-zeile', artWahl, bassSchloss, herein)); spalteAkkord.setAttribute('aria-label', 'Akkorde');

  // Schlagspur: vier Spalten Figuren, oben das Zeichen der Stimme, zu der sie gehören.
  const figurKoepfe = SCHLAGSPALTEN.map(([rolle, name, schlag]) => neu('span', 'nt-figurkopf', trommelSymbol(rolle, 14, schlag), wort(name)));
  const figurTasten = SCHLAGFIGUREN.map((f) => { const b = taste('nt-figur', `${f.name}: legt diese Figur auf die Spur`, [wort(f.name, 'nt-figurname'), schlagBild(f.reihe)], () => stelleEin({ malung: [...f.reihe], rate: 16, triole: false })); b.setAttribute('aria-pressed', 'false'); return b; });
  const spalteFigur = neu('section', 'nt-figur-spalte', neu('div', 'nt-figuren', ...figurKoepfe, ...figurTasten)); spalteFigur.setAttribute('aria-label', 'Schlagfiguren'); spalteFigur.hidden = true;

  const formReihe = neu('div', 'nt-segment nt-formen'); formReihe.setAttribute('role', 'radiogroup'); formReihe.setAttribute('aria-label', 'Form');
  const formTasten = REITERFORMEN.map((f) => { const b = taste('nt-seg nt-form', `${f.name}: ${f.hinweis}`, f.id === 'datei' ? symbol('ordner', 15) : notenZeichen(f.id, 15), () => (f.id === 'datei' && (s.form === f.id || !datei.da()) ? datei.oeffne() : f.id === 'chorsatz' && s.form === f.id && gilt && !aufbauAn ? andererSatz() : stelleEin({ form: f.id, ...(WUERFELT.has(f.id) && s.form === f.id ? { saat: s.saat + 1 } : {}) }))); b.setAttribute('role', 'radio'); formReihe.append(b); return b; });
  const aufbauTaste = taste('nt-seg nt-aufbautaste', 'Aufbau: Filterfahrt, Kick und Bass heraus, Wirbel, Anlauf und Stille vor der Eins, in einem Griff', symbol('aufbau', 15), () => aufbauZeigen(!aufbauAn));
  aufbauTaste.setAttribute('role', 'radio'); formReihe.append(aufbauTaste);
  /** Ein Zahlenfeld: ziehen, Strg + Rad, Pfeile; Doppelklick stellt die Vorgabe. Der Strich darunter zeigt die Lage im Bereich. */
  const feld = (name, min, max, form, titel, lies0, setze0, vorgabe = null) => {
    const i = neu('input'); i.type = 'range'; i.min = String(min); i.max = String(max); i.step = '1'; i.setAttribute('aria-label', name); i.title = titel;
    const z = wort('', 'nt-feldwert'), h = neu('div', 'nt-feld', wort(name), z, i);
    ruesteDrehregler(i);
    const zeige0 = () => { const v = lies0(), t = form(v), von0 = Number(i.min), bis0 = Number(i.max); if (z.textContent !== t) { z.textContent = t; i.setAttribute('aria-valuetext', t); } if (Number(i.value) !== v) i.value = String(v); h.style.setProperty('--anteil', String(bis0 > von0 ? (v - von0) / (bis0 - von0) : 0)); };
    i.addEventListener('input', () => { setze0(Number(i.value)); zeige0(); });
    if (vorgabe !== null) i.addEventListener('dblclick', () => { setze0(wert(vorgabe)); zeige0(); });
    i.addEventListener('wheel', (e) => { if (!stelltMitRad(e)) return; e.preventDefault(); const n = radweg(e, i); if (!n) return; const a = Number(i.min), b = Number(i.max), v = Math.max(a, Math.min(b, lies0() + n * (e.shiftKey || b - a < 40 ? 1 : 5))); if (v !== lies0()) { setze0(v); zeige0(); } }, { passive: false });
    return { h, i, zeige: zeige0 };
  };
  const stell = (name, was, min, max, form, titel) => feld(name, min, max, form, titel, () => werk()[was], (v) => stelleEin({ [was]: v }), () => (was === 'oktaven' ? spiel.oktaven : VORGABE[was]));
  const prozent = (v) => `${v} %`;
  const rateWahl = wahl('Rate', 'Rate: Notenwert der Schritte, T sind Triolen', RATENWAHL, (w) => stelleEin({ rate: parseInt(w, 10), triole: w.endsWith('T') }));
  const felder = [
    stell('Oktaven', 'oktaven', 1, 4, String, 'Oktaven: Umfang des Laufs, für jede Spur gemerkt'),
    stell('Länge', 'dauer', 5, 200, prozent, 'Länge jeder Note in Prozent des Schritts, über 100 binden sie sich'),
    stell('Schwung', 'schwung', 0, 100, prozent, 'Schwung: schiebt jeden zweiten Schritt nach hinten'),
    stell('Lage', 'lage', -3, 3, (v) => (v > 0 ? `+${v}` : String(v)).replace('-', '−'), 'Lage: ganze Oktaven tiefer oder höher, für jede Spur gemerkt; ein Bass beginnt von selbst eine Oktave tiefer'),
  ];
  const schlagzahl = () => sw.malung.filter(Boolean).length;
  const zahlFeld = feld('Schläge', 1, 16, String, 'Schläge: so viele, gleichmäßig verteilt; Würfeln behält die Zahl', schlagzahl, (v) => stelleEin({ malung: verteilt(v, sw.malung.length) }), 4);
  const schlagKopf = neu('div', 'nt-schlagkopf',
    taste('nt-wuerfeln', 'Würfeln: ein neuer Rhythmus mit derselben Zahl von Schlägen, passend zur Stimme', [notenZeichen('zufall', 15), wort('Würfeln', 'nt-schlosswort')], () => stelleEin({ saat: sw.saat + 1, malung: wuerfleSchlag({ saat: sw.saat + 1, schritte: sw.malung.length, zahl: schlagzahl() || 4, spalte }) })),
    neu('div', 'nt-segment', taste('nt-seg', 'Früher: die ganze Reihe einen Schritt nach links', notenZeichen('links', 15), () => stelleEin({ malung: dreheReihe(sw.malung, -1) })), taste('nt-seg', 'Später: die ganze Reihe einen Schritt nach rechts', notenZeichen('rechts', 15), () => stelleEin({ malung: dreheReihe(sw.malung, 1) }))),
    zahlFeld.h);
  const formPlatz = neu('div', 'na-formplatz', formReihe);
  const stimmTasten = STIMMEN.map((x, k) => taste('nt-seg nt-stimmtaste', x.name, x.name[0], () => { const an = chorStimmen().with(k, !chorStimmen()[k]); if (!an.some(Boolean)) { sage('Eine Stimme muss singen', 'schlecht'); return; } chorAn.set(spurSchluessel(), an); beruehrt(); laufAn(); }));
  // Ohne Vorschlag der eine Klick, der den Chor singen lässt; danach blättert dieselbe Taste durch die Oberstimmen.
  const oberWort = wort('', 'nt-schlosswort'), oberZeichen = [notenZeichen('chorsatz', 15), notenZeichen('oberstimme', 15)], oberTaste = taste('nt-wuerfeln', 'Chorsatz hören', oberWort, andererSatz);
  const chorSchloss = taste('nt-schloss', 'Rhythmus der Spur behalten', [symbol('schloss', 13), wort('Rhythmus', 'nt-schlosswort')], () => { const k = spurSchluessel(); if (!chorFrei.delete(k)) chorFrei.add(k); beruehrt(); laufAn(); });
  const chorFeld = neu('div', 'nt-chorfeld', neu('div', 'nt-segment', ...[...stimmTasten].reverse()), oberTaste, chorSchloss);
  const kopf = neu('div', 'nt-zeile nt-kopf', formPlatz, schlagKopf, chorFeld, rateWahl, ...felder.map((f) => f.h));

  const folgeReihe = neu('div', 'nt-folge'); folgeReihe.setAttribute('role', 'listbox'); folgeReihe.setAttribute('aria-label', 'Akkordfolge'); folgeReihe.setAttribute('aria-orientation', 'horizontal');
  const andere = taste('nt-klein', 'Andere Folge: legt die nächste bewährte Akkordfolge', symbol('neu', 15), () => { oeffne(); folgeNr = (folgeNr + 1) % FOLGEN.length; akkorde.forEach((_, i) => wuensche.set(wunschOrt(i), { ...speicher[FOLGEN[folgeNr][i % 4]] })); stelle = 0; beruehrt(); laufAn(); });
  const folgeZeile = neu('div', 'nt-zeile nt-folgezeile', andere, folgeReihe);

  const bildLeinwand = neu('canvas', 'nt-notenbild'); bildLeinwand.setAttribute('role', 'img');
  const bild = erstelleNotenbild(bildLeinwand);
  const satz = neu('p', 'nt-satz'); satz.setAttribute('role', 'status');
  const bildKasten = neu('div', 'nt-display nt-bildkasten', bildLeinwand);

  const rhythmus = wahl('Rhythmus', 'Rhythmus: Vorlage für die Malspur', [['', 'eigen'], ...MALVORLAGEN.map((v) => [v.id, v.name])], (id) => { const v = MALVORLAGEN.find((x) => x.id === id); if (v) stelleEin({ malung: [...v.reihe] }); });
  const malLeinwand = neu('canvas', 'nt-mal'); malLeinwand.tabIndex = 0; malLeinwand.setAttribute('role', 'slider'); malLeinwand.setAttribute('aria-valuemin', '0'); malLeinwand.setAttribute('aria-valuemax', '127');
  malLeinwand.setAttribute('aria-label', 'Rhythmus malen, Pfeil links und rechts wählt den Schritt, hoch und runter den Anschlag, Enter schaltet');
  const mal = erstelleMalspur(malLeinwand, { aendert: (r, fertig) => { werk().malung = r; beruehrt(fertig); } });
  const malKasten = neu('div', 'nt-display nt-malkasten', malLeinwand);
  const schritte = feld('Schritte', 3, 32, String, 'Schritte der Reihe: eine krumme Zahl läuft gegen den Takt', () => werk().malung.length, (n) => stelleEin({ malung: Array.from({ length: n }, (_, i) => werk().malung[i] ?? werk().malung[i % 4] ?? 96) }), 16);
  const linienFelder = [
    stell('Dichte', 'dichte', 10, 100, prozent, 'Dichte: wie viele Schritte eine Note tragen'),
    stell('Akzente', 'akzente', 0, 100, prozent, 'Akzente: wie viele Noten hart angeschlagen werden'),
    stell('Gleiten', 'gleiten', 0, 100, prozent, 'Gleiten: wie viele Noten in die nächste hinüberziehen'),
    stell('Sprünge', 'spruenge', 0, 100, prozent, 'Sprünge: wie oft ein Ton eine Oktave höher steht'),
  ];
  const schlossTasten = SCHLOESSER.map(([id, w]) => taste('nt-schloss', `${w} festhalten: bleibt beim Würfeln stehen`, [symbol('schloss', 13), wort(w, 'nt-schlosswort')], () => sperre(id)));
  const wuerfeln = taste('nt-wuerfeln', 'Würfeln: eine neue Linie, Festgehaltenes bleibt', [notenZeichen('zufall', 15), wort('Würfeln', 'nt-schlosswort')], () => stelleEin({ saat: s.saat + 1 }));
  const linienZeile = neu('div', 'nt-zeile nt-linienzeile', neu('div', 'nt-linienfelder', ...linienFelder.map((f) => f.h)), neu('div', 'nt-segment', ...schlossTasten), wuerfeln);
  const malZeile = neu('div', 'nt-zeile nt-malzeile', malKasten, neu('div', 'nt-malwahl', rhythmus, schritte.h));
  const datei = baueDateizeile({ neu, taste, feld, flaeche: wurzel, nimmt: () => !!spur && !istSchlagspur(spur), gewaehlt: () => stelleEin({ form: 'datei' }), schlecht: (t) => sage(t, 'schlecht') });

  const abFeld = feld('ab Takt', 1, 1, String, 'Erster Takt des Bereichs', () => abTakt, (v) => { abTakt = v; bereich(); }, 1);
  const takteWahl = wahl('Takte', 'Länge des Bereichs', [[1, '1 Takt'], [2, '2 Takte'], [4, '4 Takte'], [8, '8 Takte'], [16, '16 Takte'], [0, 'Ganzes Muster']], (n) => { s.takte = Number(n); bereich(); });
  const dazu = taste('nt-dazu', 'Vorhandene Noten behalten: sonst ersetzt der Vorschlag die Noten der Spur im Bereich, nur Gesungenes nie', 'Dazu', () => stelleEin({ modus: s.modus === 'dazu' ? 'ersetzen' : 'dazu' }));
  const hoeren = taste('nt-hoeren', 'Mithören: der Vorschlag klingt im laufenden Muster auf dieser Spur, bevor er geschrieben ist', symbol('kopfhoerer', 16), () => { s.hoeren = !s.hoeren; if (!s.hoeren) { nimmZurueck(); still(); } merke(); rechne(true); });
  const vorherTaste = taste('nt-vorher', 'Vorher: zum Vergleich hören, was jetzt auf der Spur steht', [symbol('vergleich', 14), wort('Vorher', 'nt-schlosswort')], () => { if (ort.spielt || !s.hoeren) { hoereAlt(!laufAlt); zeige(); } else laufAn(!laufAlt); });
  const verwerfen = taste('nt-verwerfen', 'Verwerfen (Esc)', symbol('x', 14), () => { nimmZurueck(); gilt = false; still(); ausStueck.forEach((g, i) => { if (g) wuensche.delete(wunschOrt(i)); }); rechne(); });
  const uebernehmen = taste('nt-uebernehmen', 'Übernehmen: schreibt den Vorschlag auf die Spur, ein Rückgängig-Schritt', 'Übernehmen', schreibe);
  const fuss = neu('div', 'nt-zeile nt-fuss', abFeld.h, takteWahl, dazu, satz, vorherTaste, hoeren, verwerfen, uebernehmen);
  const spalteArp = neu('section', 'nt-arp-spalte', kopf, folgeZeile, bildKasten, malZeile, linienZeile, datei.zeile, fuss); spalteArp.setAttribute('aria-label', 'Arpeggio');

  const wandelZiel = neu('p', 'nt-wandelziel');
  const wandelGitter = neu('div', 'nt-wandelgitter');
  const wandelTasten = WANDEL.map(([id, w, h]) => { const b = taste('nt-wandel', `${w}: ${h}`, notenZeichen(id, 16), () => wandle(id, w)); wandelGitter.append(b); return b; });
  const spalteWandel = neu('section', 'nt-wandel-spalte', wandelZiel, wandelGitter); spalteWandel.setAttribute('aria-label', 'Umwandeln');
  const aufbau = baueAufbauflaeche({ neu, taste, wort, studio, weg, latenz: () => latenz });
  wurzel.append(spalteTon, spalteAkkord, spalteFigur, spalteArp, spalteWandel, aufbau.wurzel);
  // Im Bild der Schlagspuren wählt ein Klick auf eine Zeile deren Stimme: So geht man durch den Satz, ohne den Reiter zu wechseln. Steht das
  // Stück da, wählt er den Akkord dieses Taktes.
  bildLeinwand.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || !spur) return;
    const r = bildLeinwand.getBoundingClientRect(), z = schlagend ? zeilen[bild.zeileBei(e.clientY - r.top)] : null, t = bild.tickBei(e.clientX - r.left);
    if (z && z.id !== spur.id) { studio.waehleStimme?.(z.nr); return; }
    if (tauschSicht) { if (t !== null) waehleStelle(Math.floor(t / teilTicks())); return; }
    if (schlagend && !gilt) return;
    if (laufAb) { laufAus(); return; }
    beruehrt(false); laufAn();
  });
  wurzel.addEventListener('keydown', (e) => { if (e.key === 'Escape' && gilt) { e.preventDefault(); e.stopPropagation(); verwerfen.click(); } });

  // ── Zustand ─────────────────────────────────────────────────────────────────────────────────────────────────────────
  const laengeMuster = () => ort.laengeTicks || TAKT;
  const taktZahl = () => Math.max(1, Math.ceil(laengeMuster() / TAKT - 1e-6));
  /** Steht das Stück da, zeigt die Leiste das ganze Muster: „ab Takt“ und „Takte“ gelten erst für einen Vorschlag. */
  const ganz = () => !gilt && !schlagend && !!spur && lesung.muster === musterId && lesung.stimmen.length > 0 && (gezielt || spurNoten().length > 0);
  const von = () => (ganz() ? 0 : (abTakt - 1) * TAKT);
  /** Mehr Takte, als das Muster hat: Übernehmen macht es so lang. */
  const laenger = () => !ganz() && s.takte > taktZahl();
  const laenge = () => (ganz() ? laengeMuster() : laenger() ? s.takte * TAKT : Math.max(1, Math.min(s.takte ? s.takte * TAKT : Infinity, laengeMuster() - von())));
  /** Eine Stelle der Folge je Takt; ein einzelner Takt teilt sich in zwei Hälften, mehr als zweiunddreißig Stellen gibt es nicht. */
  const teilTicks = () => (laenge() <= TAKT ? TAKT / 2 : Math.ceil(laenge() / TAKT / 32) * TAKT);
  const teilZahl = () => Math.max(1, Math.ceil(laenge() / teilTicks() - 1e-6));
  const unten = () => (s.form === 'grund' && spiel === TIEF ? Math.max(GRUND_AB, umfang[0]) : spiel.ab);
  const toeneFuer = (a) => akkordToene(tonart, a, unten()), toeneVon = (i) => toeneFuer(speicher[i]), nameVon = (a) => akkordName(toeneFuer(a), tonart);
  let eigene = { noten: [] };
  /** Die Noten der gewählten Spur im Muster; gesiebt wird nur, wenn sich das Muster oder die Spur geändert hat. */
  const spurNoten = () => { try { const quelle = weg().noten(musterId) ?? []; if (eigene.quelle !== quelle || eigene.spur !== spur?.id) eigene = { quelle, spur: spur?.id, noten: quelle.filter((n) => n.trackId === spur?.id) }; return eigene.noten; } catch { return []; } };
  const imBereich = (n) => tickVon(n.start) >= von() && tickVon(n.start) < von() + laenge();
  /** Was die Spur im Bereich singt: Noten mit eigener Silbe. Kein Vorschlag ersetzt sie. */
  const gesungen = () => spurNoten().filter((n) => n.silbe > 0 && imBereich(n));
  /** Welches Wort ein Ton an dieser Stelle mitsingt; 0, wo die Spur keines trägt. */
  const wortBei = (tick) => { const noten = spurNoten(); eigene.worte ??= silbenReihe(noten, spur?.id); return silbeVon({ start: { tick } }, eigene.worte); };
  const auswahl = () => { const ids = new Set(wert(studio.editor)?.notenAuswahl?.() ?? []); if (!ids.size) return []; try { return (weg().noten(musterId) ?? []).filter((n) => ids.has(n.id)); } catch { return []; } };
  const mono = () => istEinstimmig(spur);

  // ── Die Akkorde des Stücks
  const beginn = (i) => von() + i * teilTicks(), schluss = (i) => Math.min(beginn(i) + teilTicks(), von() + laenge());
  const wunschOrt = (i) => `${musterId}/${beginn(i)}`, strich = () => [beginn(strecke[0]), schluss(strecke[1])];
  /** Die Tonspuren des Musters; neu gelesen wird nur, wenn sich das Stück geändert hat. */
  function liesStimmen() {
    let quelle = []; try { quelle = weg().noten(musterId) ?? []; } catch { /* noch kein Muster */ }
    // Nach der Quittung kommt dieselbe Notenliste noch einmal, nur als neue Liste: Dann gilt alles weiter.
    const gleich = lesung.quelle === quelle || (lesung.quelle?.length === quelle.length && quelle.every((n, i) => n === lesung.quelle[i]));
    if (gleich && lesung.tracks === projekt?.tracks && lesung.sources === projekt?.sources && lesung.muster === musterId) { if (probe) probe.quelle = quelle; lesung.quelle = quelle; return; }
    const ids = projekt?.globalSequencer?.trackIds ?? [], spuren = ids.map((id) => projekt.tracks.find((t) => t.id === id)).filter(Boolean), katalog = wert(studio.katalog) ?? null;
    const umfangVon = (id) => tonUmfang(katalog, studio.geraetDerSpur?.(ids.indexOf(id))?.t?.geraet ?? null), stimmen = tonstimmen(spuren, quelle, umfangVon);
    const mit = new Set(stimmen.map((x) => x.id)), toene = quelle.filter((n) => mit.has(n.trackId));
    lesung = { quelle, tracks: projekt?.tracks, sources: projekt?.sources, muster: musterId, spuren, umfangVon, stimmen, toene, stand: gedaechtnis.stand(musterId, toene), gefroren: eingefroreneSpuren(projekt, musterId), stellen: new Map() }; probe = null;
  }
  /** Der Akkord eines Taktes: der gewählte, sonst der gelesene. */
  function taktAkkord(t) {
    const z = `takt/${t}/${tonart.grundton}/${tonart.leiter}`, e = Math.min(t + TAKT, laengeMuster());
    if (!lesung.stellen.has(z)) { const g = gewaehlterAkkord(lesung.stand, t, e, tonart); lesung.stellen.set(z, g ? { ...g, sicher: true } : akkordLesen(lesung.stimmen, t, e, tonart)); }
    return lesung.stellen.get(z);
  }
  /** Fasst eine Stelle mehrere Takte, nennt sie den ersten; `gemischt` heißt, es kommen noch andere. */
  function liesStelle(i) {
    const a = beginn(i), b = Math.min(schluss(i), laengeMuster()), ort0 = `${a}/${b}/${tonart.grundton}/${tonart.leiter}`; if (b <= a || !lesung.stimmen.length) return null;
    if (!lesung.stellen.has(ort0)) {
      const g = gewaehlterAkkord(lesung.stand, a, b, tonart), l = [];
      if (!g) { if (b - a < TAKT) l.push(akkordLesen(lesung.stimmen, a, b, tonart)); else for (let t = a; t < b; t += TAKT) l.push(taktAkkord(t)); }
      const da = l.filter(Boolean); lesung.stellen.set(ort0, g ? { ...g, sicher: true } : da.length ? { ...da[0], gemischt: da.some((x) => !gleicherAkkord(tonart, x, da[0])) } : null);
    }
    return lesung.stellen.get(ort0);
  }
  /** Was die Leiste zeigt: ohne offenen Vorschlag das Stück, mit einem zuerst die Wahl. Wo nichts steht, trägt der Akkord davor. */
  function liesFolge() {
    liesStimmen();
    const t = teilZahl(), wunsch = Array.from({ length: t }, (_, i) => wuensche.get(wunschOrt(i)) ?? null); let letzter = null;
    // Wechselt der gezeigte Bereich, bleibt derselbe Takt gewählt.
    if (raster !== (raster = `${musterId}/${von()}/${teilTicks()}`)) stelle = Math.floor((stelleTick - von()) / teilTicks());
    stelle = Math.max(0, Math.min(t - 1, stelle)); stelleTick = beginn(stelle); ausStueck = wunsch.map((_, i) => liesStelle(i));
    akkorde = wunsch.map((w, i) => {
      const g = ausStueck[i], wieder = () => { for (let j = i - 4; j >= 0; j -= 4) if (wunsch[j]) return wunsch[j]; return null; };
      // Eine Vermutung weicht der eigenen Wahl, solange der Grundton stimmt: Vom Vorhalt klingt im Bass nur der Grundton.
      const da = gilt ? w ?? g ?? wieder() : g && !(w && !g.sicher && klasse(toeneFuer(w)[0]) === klasse(toeneFuer(g)[0])) ? g : w ?? wieder();
      letzter = da ?? letzter; return letzter ?? speicher[i % 4];
    });
    strecke = gilt || eng ? [stelle, stelle] : zusammen(stelle);
    const z = gilt ? stelleZeichen : `${musterId}|${stelle}|${toeneFuer(akkorde[stelle]).map(klasse)}`;
    if (z !== stelleZeichen) { stelleZeichen = z; platz = speicher.findIndex((p) => gleicherAkkord(tonart, p, akkorde[stelle])); }
  }
  /** Liegt ein Akkord über mehrere Stellen, gehören sie zusammen. */
  function zusammen(i) {
    const bindet = (k) => k >= 0 && k + 1 < akkorde.length && gleicherAkkord(tonart, ausStueck[k], ausStueck[k + 1]) && liegtUeber(lesung.stimmen, schluss(k));
    let a = i, b = i; while (bindet(a - 1)) a -= 1; while (bindet(b)) b += 1; return [a, b];
  }
  /** Der Bass bleibt von selbst liegen, wenn er im Muster steht und an dieser Stelle jemand anderes Töne spielt. Spielt er hier allein, tauscht die Kachel ihn. */
  const haelt = () => bassHaelt.get(musterId) ?? (lesung.stimmen.some((x) => x.steht) && mitspieler(lesung.stimmen, ...strich()).some((x) => !x.bass));
  /** Die Takte, die ein Tausch anfasst: In einer Stelle mit mehreren Akkorden sind es nur die, die den genannten tragen. */
  function takteHier() {
    const [a, b] = strich(), x = akkorde[stelle], l = []; if (!x?.gemischt) return [[a, b]];
    for (let t = a; t < b; t += TAKT) if (gleicherAkkord(tonart, taktAkkord(t), x)) l.push([t, Math.min(b, t + TAKT)]);
    return l.length ? l : [[a, b]];
  }
  /** Jeder Takt, über dem derselbe Akkord steht und in dem jemand mitgeht. Wo nichts klingt, trägt die Leiste nur den Namen davor weiter; wo nur der Bass liegt
   *  und bleibt, ist er eine Vermutung, und der Tausch änderte dort nichts. */
  function takteUeberall() {
    const x = akkorde[stelle], hier = takteHier(), drin = (t) => hier.some(([a, b]) => t >= a && t < b), halt = haelt(), l = [];
    const nimm = (t, bis) => {
      const z = `mit/${t}/${bis}/${halt}`; if (!lesung.stellen.has(z)) lesung.stellen.set(z, mitspieler(lesung.stimmen, t, bis, halt).length > 0);
      if (lesung.stellen.get(z)) l.push([t, bis]);
    };
    for (const [a, b] of hier) for (let t = a; t < b; t += TAKT) nimm(t, Math.min(b, t + TAKT));
    akkorde.forEach((y, i) => { if (ausStueck[i]) for (let t = beginn(i); t < schluss(i); t += TAKT) if (!drin(t) && gleicherAkkord(tonart, (y.gemischt && taktAkkord(t)) || y, x)) nimm(t, Math.min(schluss(i), t + TAKT)); });
    return l.length ? l.sort((a, b) => a[0] - b[0]) : hier;
  }
  const bereiche = () => (ueberall ? takteUeberall() : takteHier());
  const wieLang = (l) => new Set(l.flatMap(([a, b]) => Array.from({ length: Math.ceil((b - a) / TAKT) }, (_, i) => Math.floor(a / TAKT) + i))).size;
  const inTakten = (l = bereiche(), nennen = ueberall) => { const n = wieLang(l); return !nennen && !akkorde[stelle]?.gemischt ? '' : n === 1 ? ' in einem Takt' : ` in ${n} Takten`; };
  /** Bringt Umschalt hier mehr? Dann steht es im Satz und an den Kacheln. */
  const mehrMitUmschalt = () => { const n = wieLang(takteUeberall()); return n > wieLang(takteHier()) ? `mit Umschalt in allen ${n} Takten` : ''; };
  const spieler = () => { const halt = haelt(); return [...new Set(bereiche().flatMap(([a, b]) => mitspieler(lesung.stimmen, a, b, halt)))]; };
  /** Tauscht eine Kachel im Stück? Nie bei offenem Vorschlag; auf einer leeren Spur erst, wenn man eine Stelle angetippt hat. */
  const tauscht = () => !!spur && !gilt && !schlagend && (gezielt || spurNoten().some(imBereich)) && spieler().length > 0;
  const inSpuren = (n) => (n === 1 ? 'in einer Spur' : `in ${n} Spuren`);
  function taktWort() {
    const [a, b] = strich(), t = Math.floor(a / TAKT) + 1, bis = Math.ceil(b / TAKT);
    return b - a < TAKT ? `Takt ${t} ${a % TAKT ? 'hinten' : 'vorn'}` : bis > t ? `Takt ${t}–${bis}` : `Takt ${t}`;
  }
  const bleibt = () => [haelt() && lesung.stimmen.some((x) => x.bass) && 'Bass bleibt', lesung.gefroren.length && `${lesung.gefroren.join(', ')} eingefroren, bleibt`].filter(Boolean);
  const sagStand = () => { if (satz.dataset.art !== 'gut' && satz.dataset.art !== 'schlecht') sage([`${taktWort()}: ${nameVon(akkorde[stelle])}${akkorde[stelle].gemischt ? ' …' : ''}`, `${lesung.gefroren.length ? '' : 'Akkord antippen '}tauscht ${inSpuren(spieler().length)}`, mehrMitUmschalt(), ...bleibt()].filter(Boolean).join(' · ')); };
  /** Steht der Akkord dieser Kachel an der gewählten Stelle schon da? */
  const stehtDa = (i) => !akkorde[stelle].gemischt && gleicherAkkord(tonart, speicher[i], akkorde[stelle]);
  function sageTausch(i) {
    sage(stehtDa(i) ? `${taktWort()}: ${nameVon(akkorde[stelle])}` : [`${ueberall ? '' : `${taktWort()}: `}${nameVon(akkorde[stelle])} → ${nameVon(speicher[i])}${inTakten()}`, inSpuren(spieler().length), ...bleibt()].join(' · '));
  }
  function tauschAuf(i) {
    const marke = `${JSON.stringify(speicher[i])}|${bereiche()}|${haelt()}|${tonart.grundton}/${tonart.leiter}`;
    if (probe?.marke === marke && probe.quelle === lesung.quelle) return probe;
    const neu = { ...speicher[i] };
    probe = { marke, neu, quelle: lesung.quelle, ...akkordTauschen({ noten: lesung.toene, spuren: lesung.spuren, umfangVon: lesung.umfangVon, bereiche: bereiche(), neu, tonart, haelt: haelt(), stand: lesung.stand, kennung: weg().neueKennung }) };
    return probe;
  }
  function schaue(i) { schau = i; sageTausch(i); zeigeStimmen(); zeichne(); }
  /** Die Stellen der Leiste, in denen ein Tausch etwas anfasst. Mit Umschalt leuchten sie auf. */
  const gehtMit = () => { const l = bereiche(); return akkorde.map((_, i) => l.some(([a, b]) => a < schluss(i) && b > beginn(i))); };
  /** Im Stand klingt an, wie der Abschnitt danach beginnt: jede Spur mit ihrem eigenen Klang. */
  function hoereNoten(noten) {
    if (ort.spielt || !s.hoeren) return;
    still();
    for (const x of anklang(noten, ...takteHier()[0])) { const a = adresseVonSpur(projekt, x.spur); if (a) hoerer.spiele(a, x.toene, { staerke: x.staerke, dauerMs: 900, silbe: x.silbe }); }
  }
  function hoereTausch(i) {
    const r = tauschAuf(i), fort = new Set([...r.weg, ...r.setzen.map((n) => n.id)]);
    hoereNoten([...lesung.toene.filter((n) => !fort.has(n.id)), ...r.setzen]); schaue(i);
  }
  function nimmTausch(i) {
    liesProjekt(); liesFolge(); if (!tauscht()) return;
    const r = tauschAuf(i), wo = ueberall ? `${nameVon(akkorde[stelle])} → ` : `${taktWort()}: `, zahl = spieler().length, rest = bleibt(), takte = inTakten(); platz = i;
    if (!r.weg.length && !r.setzen.length) { sage(`${taktWort()}: ${nameVon(r.neu)} steht schon da`, 'gut'); zeige(); return; }
    gedaechtnis.merke(musterId, r.stand); tauschTonart = tonart;
    gehtMit().forEach((ja, k) => { if (ja) wuensche.delete(wunschOrt(k)); });
    getauscht = { ort: `${musterId}/${strich()}`, neu: r.neu }; geschrieben = null; probe = null; folgeReihe.dataset.klingt = '';
    void fuehreAus({ weg: r.weg, setzen: r.setzen }, [`${wo}${nameVon(r.neu)}${takte}`, inSpuren(zahl), ...rest].join(' · ')); rechne();
  }
  function waehleStelle(i) {
    // Der erste Tipp nimmt den ganzen Akkord, der zweite nur diesen Takt.
    const lauf = gilt ? [i, i] : zusammen(i);
    eng = !gilt && lauf[1] > lauf[0] && strecke.join() === lauf.join(); stelle = i; gezielt = true; satz.dataset.art = ''; rechne();
    if (!gilt && ausStueck[i]) hoereNoten(lesung.toene);
    else if (gilt && !ort.spielt && s.form === 'chorsatz') spieleAn(chorBei(i), 0);
    folgeReihe.children[i]?.focus();
  }

  // ── Der Chorsatz
  const chorStimmen = () => chorAn.get(spurSchluessel()) ?? [true, true, true, true];
  /** Die Akkorde des Bereichs, gleiche hintereinander als einer. Fasst eine Stelle der Leiste mehrere Takte, liest der Chor jeden für sich. */
  function chorTeile() {
    const teile = [];
    akkorde.forEach((x, i) => {
      for (let t = beginn(i); t < schluss(i); t += TAKT) {
        const a = (x.gemischt && taktAkkord(t)) || x, dauer = Math.min(TAKT, schluss(i) - t), vor = teile.at(-1);
        if (vor && gleicherAkkord(tonart, vor.a, a)) vor.dauer += dauer; else teile.push({ a, start: t - von(), dauer });
      }
    });
    return teile;
  }
  /** Was die anderen Spuren und die gesungene Zeile lange halten: Daran reibt sich der Chor nicht, und unter einer Melodie bleibt auch sein Sopran. */
  function darueber(a, b) {
    const meide = new Set(); let deckel = 127;
    for (const x of lesung.stimmen) if (!x.bass) for (const n of x.noten) {
      if (x.id === spur.id && !(n.silbe > 0)) continue;
      const t = tickVon(n.start); if (t >= b) break;
      if (Math.min(b, t + tickVon(n.duration)) - Math.max(a, t) < VIERTEL) continue;
      meide.add(n.pitch); if (x.linie && n.pitch >= 67) deckel = Math.min(deckel, n.pitch);
    }
    return { deckel, meide: [...meide].sort((x, y) => x - y) };
  }
  /** Der Rhythmus, der auf der Spur schon steht: ihre Griffe mit Länge und Anschlag, von einer gesungenen Zeile jede Silbe. Null, wo sie nur lange
   * Akkorde hält oder eine Melodie spielt. */
  function griffeDerSpur() {
    const je = new Map(), worte = gesungen();
    for (const n of worte.length > 1 ? worte : ursprung()) { const t = Math.round((tickVon(n.start) - von()) / 30) * 30; if (!je.has(t)) je.set(t, []); je.get(t).push(n); }
    const l = [...je].sort((a, b) => a[0] - b[0]).map(([start, g]) => ({ start, dauer: Math.max(...g.map((n) => tickVon(n.duration))), staerke: g.reduce((x, n) => x + n.velocity, 0) / g.length, zahl: g.length }));
    if (worte.length > 1) return l.map((g) => ({ ...g, staerke: NEBEN_GESANG * g.staerke }));
    if (l.length < 2 || l.filter((g) => g.zahl > 1).length < 0.5 * l.length) return null;
    return l.some((g) => g.start % TAKT > 60 || g.dauer < 0.75 * TAKT) ? l : null;
  }
  /** Vier Stimmen über den Akkorden der Leiste. Was auf dieser Spur schweigt, steht blass im Bild: Es gehört auf eine andere. */
  function chor() {
    const teile = chorTeile(), a = von(), e = a + laenge(), an = chorStimmen();
    const w = { akkorde: teile.map((x) => akkordKlassen(tonart, x.a)), umfang, leitton: klasse(tonart.grundton - 1), hoeher: s.lage, kreis: a === 0 && e >= laengeMuster(),
      bassDa: lesung.stimmen.some((x) => x.bass && x.id !== spur.id && x.noten.some((n) => tickVon(n.start) >= a && tickVon(n.start) < e)), ueber: teile.map((x) => darueber(a + x.start, a + x.start + x.dauer)) };
    const zeichen = JSON.stringify(w); if (chorMerk.zeichen !== zeichen) chorMerk = { zeichen, saetze: chorsatz(w) };
    chorGriffe = griffeDerSpur();
    // So laut wie das, was er ersetzt; neben einer gesungenen Zeile leiser als sie.
    const worte = gesungen(), da = worte.length ? worte : ursprung(), staerke = da.length ? (worte.length ? NEBEN_GESANG : 1) * da.reduce((x, n) => x + n.velocity, 0) / da.length : undefined;
    // Singt die Zeile einen Ton selbst, setzt sich keine Stimme darauf: Dasselbe Wort zweimal auf einem Ton löscht sich teils aus.
    const belegt = (n) => worte.some((w) => w.pitch === n.ton && Math.abs(tickVon(w.start) - a - n.start) <= EIN_ANSCHLAG);
    const alle = chorNoten(chorMerk.saetze[chorArt % chorMerk.saetze.length], teile, chorFrei.has(spurSchluessel()) ? null : chorGriffe, staerke).filter((n) => !belegt(n));
    chorStill = alle.filter((n) => !an[n.stimme]); return alle.filter((n) => an[n.stimme]);
  }
  /** Was der Chor an einer Stelle der Leiste singt; im Rhythmus der Spur der erste Griff darin. */
  function chorBei(i) {
    const a = beginn(i) - von(), b = schluss(i) - von(), erste = neuNoten.find((n) => n.start < b && n.start + n.dauer > a + 120), t = erste ? Math.max(a, erste.start) + EIN_ANSCHLAG : a;
    return [...new Set([...neuNoten, ...bleibend].filter((n) => n.start <= t && n.start + n.dauer > t + 120).map((n) => n.ton))];
  }
  function andererSatz() { if (gilt) chorArt = (chorArt + 1) % chorMerk.saetze.length; beruehrt(); laufAn(); }
  /** Steht das Stück da, rechnet der Satz im Leerlauf vor: Kein Tausch wartet auf ihn, und der Klick findet ihn fertig. */
  function rechneVor() {
    if (ruheUhr) return;
    const tat = () => { ruheUhr = 0; if (sicht && !gilt && !schlagend && !aufbauAn && s.form === 'chorsatz' && tauscht()) { chor(); zeigeChor(true); } };
    ruheUhr = globalThis.requestIdleCallback ? requestIdleCallback(tat, { timeout: 600 }) : setTimeout(tat, 40);
  }

  // ── Auf Probe im laufenden Muster
  /** Was der Vorschlag ersetzt: die Noten der Spur im Bereich, auch solange an ihrer Stelle die Probe steht. Gesungenes bleibt. */
  const ursprung = () => aufProbe?.alt ?? spurNoten().filter((n) => imBereich(n) && !(n.silbe > 0));
  /** Steht die Probe noch so da? */
  const stehtNoch = () => { const da = new Map(spurNoten().map((n) => [n.id, n])); return aufProbe.da.every((n) => { const x = da.get(n.id); return x && x.pitch === n.pitch && tickVon(x.start) === tickVon(n.start) && tickVon(x.duration) === tickVon(n.duration); }); };
  /** Was auf derselben Höhe schon klingt, behält seine Kennung: Beim Wechsel singt es durch, statt neu anzusetzen. */
  function mitKennung(liste, da) {
    const frei = new Set(da);
    return liste.map((n) => {
      const a = tickVon(n.start), e = a + tickVon(n.duration); let best = null, weit = 0;
      for (const k of frei) if (k.pitch === n.pitch) { const d = Math.min(e, tickVon(k.start) + tickVon(k.duration)) - Math.max(a, tickVon(k.start)); if (d > weit) { weit = d; best = k; } }
      if (!best) return n;
      frei.delete(best); const x = { ...n, id: best.id }; return JSON.stringify(x) === JSON.stringify(best) ? best : x;
    });
  }
  /** Stellt `liste` an die Stelle dessen, was gerade dasteht. */
  function stelleHin(liste) {
    const e = aufProbe, bleibt = new Set(liste.map((n) => n.id)), alt = new Set(e.da), fort = e.da.filter((n) => !bleibt.has(n.id)).map((n) => n.id), setzen = liste.filter((n) => !alt.has(n)); e.da = liste;
    const gescheitert = (f) => { if (aufProbe !== e) return; aufProbe = null; gilt = false; hoereAlt(false); sage(String(f?.message ?? f), 'schlecht'); rechne(); };
    try { const r = fort.length || setzen.length ? weg().aendereNoten({ ziel: { muster: e.muster }, weg: fort, setzen }) : null; r?.bestaetigt?.catch?.(gescheitert); } catch (f) { gescheitert(f); }
  }
  /**
   * Läuft das Muster, tritt der Chorsatz gleich im Stück an die Stelle der alten Töne, auf Probe: Man hört ihn statt ihrer, nicht dazu. Erst
   * „Übernehmen“ lässt ihn stehen.
   */
  function probiere() {
    if (!(ort.spielt && ort.klingt === musterId && gilt && s.hoeren && s.form === 'chorsatz' && s.modus === 'ersetzen' && neuNoten.length) || schlagend || aufbauAn || laenger()) { nimmZurueck(); return; }
    const alt = ursprung(); if (!alt.length) return; // Auf einer leeren Spur gibt es nichts zu ersetzen: Dort klingt der Vorschlag von selbst allein.
    aufProbe ??= { spur: spur.id, muster: musterId, alt, da: alt, satz: alt };
    aufProbe.satz = mitKennung(alsNoten(neuNoten, { spur: spur.id, von: von(), laenge: laenge(), modus: spur.content?.instrument?.noteMode ?? 'gate', kennung: weg().neueKennung }), aufProbe.da);
    if (!laufAlt) stelleHin(aufProbe.satz);
  }
  function nimmZurueck() {
    if (!aufProbe) return;
    if (!laufAlt) stelleHin(aufProbe.alt);
    aufProbe = null; if (laufAlt) hoereAlt(false); else plane();
  }

  /** Der Reiter trägt die Farbe der gewählten Spur: auf dem Glas leuchtend, auf der Platte in der Fassung des Themas. */
  let familie = '';
  function faerbe(f) {
    if (f === familie) return;
    familie = f;
    if (f) { wurzel.style.setProperty('--nt-farbe', `var(--familie-${f}-display)`); wurzel.style.setProperty('--nt-farbe-platte', `var(--familie-${f}-bogen)`); }
    else { wurzel.style.removeProperty('--nt-farbe'); wurzel.style.removeProperty('--nt-farbe-platte'); }
  }
  /** Die Kennungen des letzten Übernehmens: Nimmt Zurück sie weg, geht auch der Satz, der sie meldet. */
  let geschrieben = null;
  function sage(t, art = '') { satz.textContent = t; satz.dataset.art = art; }
  /** Ein neuer Vorschlag geht von dem aus, was die Leiste gerade zeigt. */
  function oeffne() {
    if (gilt || !spur) return;
    const stueck = ganz(), hier = beginn(stelle); if (stueck) for (const k of [...wuensche.keys()]) if (k.startsWith(`${musterId}/`)) wuensche.delete(k);
    akkorde.forEach((x, i) => { const { sicher, ...akkord } = x; wuensche.set(wunschOrt(i), akkord); });
    gilt = true; if (stueck && gezielt && s.takte) abTakt = Math.floor(hier / TAKT) + 1;
    klemmeTakt(); stelleTick = hier; liesFolge(); // Ab hier zählt die Leiste im Bereich des Vorschlags.
  }
  function beruehrt(sichern = true) { if (laufAlt) laufAus(); oeffne(); if (sichern) merke(); rechne(true); }
  /** Die Form „Aufbau“ zeigen oder zurück zu den Noten der Spur; die Formenreihe zieht mit um. */
  function aufbauZeigen(ja) {
    if (aufbauAn === ja) return;
    const fokus = formReihe.contains(document.activeElement); nimmZurueck();
    aufbauAn = ja; wurzel.dataset.form = ja ? 'aufbau' : ''; (ja ? aufbau.formPlatz : formPlatz).append(formReihe);
    if (ja) hoerer.setze(null); else aufbau.still();
    if (fokus) aufbauTaste.focus({ preventScroll: true });
    merke(); rechne();
  }
  function stelleEin(teil) {
    if ('form' in teil) { aufbauZeigen(false); chorArt = 0; }
    for (const [k, v] of Object.entries(teil)) (schlagend && k in sw ? sw : s)[k] = v;
    if (spur && ('lage' in teil || 'oktaven' in teil)) { const k = spurSchluessel(); lagen.delete(k); lagen.set(k, [s.lage, s.oktaven]); }
    beruehrt();
    if ('form' in teil || 'saat' in teil || (schlagend && 'rate' in teil && 'malung' in teil)) laufAn();
  }

  /** Hält einen Teil der Linie fest oder gibt ihn frei. Einer bleibt frei: Sonst gäbe es nichts zu würfeln. */
  function sperre(id) {
    const zu = !sperren[id];
    if (zu && SCHLOESSER.every(([x]) => x === id || sperren[x])) { sage('Ein Teil muss frei bleiben', 'schlecht'); return; }
    if (zu) basis = linienNoten;
    sperren = { ...sperren, [id]: zu };
    zeige();
  }
  /** Die gewürfelte Linie als Wunschnoten, in der Lage der Spur und auf dem gewählten Raster. */
  function linie() {
    const r = wuerfleLinie({ noten: basis, spur: spur.id, laenge: laenge(), tonart, saat: s.saat, kennung: () => 'vorschlag', lage: spiel.ab + 12 * s.lage, raster: rateTicks(s.rate, s.triole),
      dichte: s.dichte / 100, akzente: s.akzente / 100, gleiten: s.gleiten / 100, oktaven: s.spruenge / 100, sperren });
    linienNoten = r.setzen ?? [];
    return linienNoten.map((n) => ({ start: tickVon(n.start), dauer: tickVon(n.duration), ton: n.pitch, staerke: n.velocity }));
  }

  /** Linie und Datei gehen ihren eigenen Weg: Akkordfolge und Malspur gelten für sie nicht, also leuchtet dort auch nichts mit. */
  const eigeneQuelle = () => !schlagend && (s.form === 'linie' || s.form === 'datei');
  /** Der Ausschnitt der Datei in der Lage der Spur; was dazu zu sagen ist, steht im Fuß. */
  function ausDatei() { const r = datei.schnitt(laenge(), s.lage, umfang); dateiSatz = r.satz; return r.noten; }
  /** Die Reihe als Schläge auf dem Ton der Spur; Umlauf, Rate und Schwung rechnet das Arpeggio. */
  const schlaege = () => arpeggio({ ...sw, form: 'auf', folge: [[schlagTon(spur, spurNoten())]], teilTicks: laenge(), laenge: laenge(), dauer: 100, oktaven: 1, lage: 0, fuehren: false });
  /** Die Stimmen im Bild: alle Schlagspuren in ihrer Reihenfolge, bei vielen nur die desselben Geräts. */
  function schlagzeilen(ids) {
    const g = (nr) => studio.geraetDerSpur?.(nr) ?? null, geraetId = (nr) => g(nr)?.t?.geraet?.id ?? null;
    const alle = ids.map((id, nr) => ({ id, nr, t: projekt.tracks.find((t) => t.id === id) })).filter((z) => z.t && istSchlagspur(z.t));
    const eigen = alle.find((z) => z.id === spur.id), liste = alle.length <= ZEILEN_MAX ? alle : alle.filter((z) => z === eigen || (geraetId(z.nr) && geraetId(z.nr) === geraetId(eigen.nr))).slice(0, 2 * ZEILEN_MAX);
    return liste.map(({ id, nr, t }) => ({ id, nr, name: schlagWort((g(nr) && !g(nr).einzeln ? g(nr).rollenName : studio.name?.(nr)) ?? t.name ?? `Spur ${nr + 1}`) }));
  }

  function tippe(i, alle = false) {
    if (tauscht()) { ueberall = alle; nimmTausch(i); return; }
    oeffne(); platz = i;
    if (alle) akkorde.forEach((_, k) => wuensche.set(wunschOrt(k), { ...speicher[i] }));
    else { wuensche.set(wunschOrt(stelle), { ...speicher[i] }); stelle = (stelle + 1) % akkorde.length; }
    const hier = stelle, singt = s.form === 'chorsatz' && !schlagend;
    if (!ort.spielt && spur) { if (singt) laufAus(); else spieleAn(toeneVon(i)); }
    beruehrt();
    // Der Chor klingt, wie er an dieser Stelle singt; die anderen Akkorde können sich dafür mitbewegt haben.
    if (!ort.spielt && spur && singt) spieleAn(chorBei(alle ? hier : (hier + akkorde.length - 1) % akkorde.length), 0);
  }
  function spieleAn(toene, heben = 12 * s.lage) {
    const a = adresseVonSpur(projekt, spur?.id); if (!a) return;
    laufAus(); hoerer.spiele(a, (mono() ? toene.slice(0, 1) : toene).map((t) => t + heben), { dauerMs: heben || s.form !== 'chorsatz' ? 520 : 900, silbe: wortBei(beginn(stelle)) });
  }
  /** Eine Kachel wird ein anderer Akkord. */
  function kachelSetzen(i, p) {
    const alt = speicher[i], imStueck = tauscht();
    if (!imStueck) { oeffne(); akkorde.forEach((x, k) => { if (gleicherAkkord(tonart, x, alt)) wuensche.set(wunschOrt(k), { ...p }); }); }
    speicher = speicher.map((x, k) => (k === i ? p : x)); platz = i; speicherSichern();
    if (!ort.spielt) spieleAn(toeneVon(i));
    if (imStueck) rechne(); else beruehrt();
  }
  function stufeSetzen(i, d) { const p = speicher[i]; kachelSetzen(i, { stufe: (((p.stufe ?? 0) + d) % 7 + 7) % 7, art: p.art ?? 3 }); }
  function artSetzen(a) { if (platz >= 0) kachelSetzen(platz, { stufe: speicher[platz].stufe ?? 0, art: a }); }
  function ausNoten() {
    const toene = [...new Set(auswahl().map((n) => n.pitch))].slice(0, 8);
    if (!toene.length) { sage('Zuerst im Reiter Noten die Töne des Akkords wählen'); return; }
    const i = platz < 0 ? speicher.length - 1 : platz, imStueck = tauscht();
    if (!imStueck) { oeffne(); wuensche.set(wunschOrt(stelle), { toene }); }
    speicher[i] = { toene }; platz = i; speicherSichern(); if (imStueck) rechne(); else beruehrt();
  }
  function setzeTonart(t) { if (!projekt || !tonartPruefen(t)) return; tonartWaehlen(projekt, t); sichereSpaeter('tonart', tonartPruefen(t)); }
  const speicherSichern = () => sichereSpaeter('akkordspeicher', speicher.map((p) => ({ ...p })));

  /** Tonart und Akkordspeicher gehören ins Projekt. Geschrieben wird gesammelt und erst, wenn der Schreibweg ruht. */
  function sichereSpaeter(name, was) {
    sicherOffen = { ...sicherOffen, [name]: was }; clearTimeout(sicherUhr); sicherUhr = setTimeout(sichere, 1200);
  }
  async function sichere() {
    if (!sicherOffen) return;
    const editor = wert(studio.editor), paket = sicherOffen;
    if (typeof editor?.erweiterungSetzen !== 'function') return;
    if (weg().zustand?.() === 'sichert' || ort.spielt) { sicherUhr = setTimeout(sichere, 1500); return; }
    sicherOffen = null;
    try { await editor.erweiterungSetzen(paket); } catch { sicherOffen = { ...paket, ...sicherOffen }; clearTimeout(sicherUhr); sicherUhr = setTimeout(sichere, 4000); }
  }

  /** Die Glieder des Ablaufs, solange er an ist: Sie sagen, welches Muster auf dieses folgt. */
  function ablaufJetzt() {
    try { const q = weg()?.projekt?.()?.globalSequencer?.state; return q?.chainEnabled ? (q.chain ?? []).map((g) => `${g.patternId}:${g.repeats}`).join() : ''; } catch { return ''; }
  }

  function projektJetzt() { try { return weg()?.projekt?.() ?? null; } catch { return null; /* noch keins offen */ } }
  function liesProjekt() {
    const p = projektJetzt();
    projekt = p; ort = ortJetzt(); musterId = ort.musterId ?? null; klemmeTakt();
    const nr = Number(wert(studio.stimme) ?? stimme), ids = p?.globalSequencer?.trackIds ?? [];
    spur = p?.tracks?.find((t) => t.id === ids[Number.isInteger(nr) ? nr : stimme]) ?? null;
    const katalog = wert(studio.katalog) ?? null, geraet = studio.geraetDerSpur?.(Number.isInteger(nr) ? nr : stimme)?.t?.geraet ?? null;
    spiel = spielLage(spur, katalog, geraet); umfang = tonUmfang(katalog, geraet);
    [s.lage, s.oktaven] = lagen.get(spurSchluessel()) ?? [VORGABE.lage, spiel.oktaven];
    const dort = spiel === TIEF ? 'tief' : spiel === CHOR && !mono() ? 'chor' : 'hoch';
    // Eine gelesene Datei bleibt stehen: Ihre Spuren sollen sich auf mehrere hier verteilen lassen.
    if (dort !== seite) { seite = dort; s.malung = [...jeLage[seite].malung]; s.takte = jeLage[seite === 'chor' ? 'chor' : 'hoch'].takte; klemmeTakt(); if (s.form !== 'datei') s.form = jeLage[seite].form; }
    schlagend = !!spur && istSchlagspur(spur);
    if (!p) return;
    if (schlagend) { zeilen = schlagzeilen(ids); spalte = schlagSpalte(spur.content?.instrument?.name, spur.name); }
    if ((p.id ?? null) !== projektId) {
      projektId = p.id ?? null; gilt = false; aufProbe = null; tauschTonart = null; sicherOffen = null; clearTimeout(sicherUhr); wuensche.clear(); bassHaelt.clear(); eng = gezielt = false; stelle = stelleTick = 0; stelleZeichen = '';
      const merk = p.extensions?.akkordspeicher; speicher = SPEICHER_VORGABE.map((_, i) => platzPruefen(Array.isArray(merk) ? merk[i] : null, i));
    }
    // Dieselbe Antwort wie im Kopf der Noten: alle Muster des Stücks, ohne Schlagspuren.
    const s0 = stueckTonart(p), gross = Math.max(...s0.gewichte, 1e-9);
    [vorschlag = null, zweiter = null] = s0.vorschlaege; gewichte = s0.gewichte.map((x) => x / gross);
    tonart = tonartVon(p) ?? tauschTonart ?? geltendeTonart(p) ?? { grundton: 9, leiter: 'moll' };
  }
  /** „ab Takt“ bleibt im Muster, auch nach dem Wechsel auf ein kürzeres: Sonst schriebe „4 Takte“ hinter dessen Ende. */
  function klemmeTakt() { const n = taktZahl(); abTakt = Math.max(1, Math.min(abTakt, n - (s.takte || n) + 1)); }
  function bereich() { nimmZurueck(); klemmeTakt(); merke(); rechne(true); }

  /** `griff`: Eine Hand hat den Vorschlag geändert oder das Muster gestartet. Nur dann geht er auf Probe ins Stück, nie von selbst. */
  function rechne(griff = false) {
    if (!sicht) return;
    liesProjekt();
    if (aufbauAn) {
      let noten = []; try { noten = weg().noten(musterId) ?? []; } catch { /* noch kein Muster */ }
      faerbe(spur ? familieVon(spur) : null); zeigeFormen(!mono()); ablaufMarke = ablaufJetzt();
      aufbau.rechne(projekt && musterId ? { projekt, musterId, noten, katalog: wert(studio.katalog) ?? null, spur, bpm: bpmVon(projekt, 'global', musterId) } : null);
      return;
    }
    if (aufProbe && (aufProbe.muster !== musterId || aufProbe.spur !== spur?.id)) { nimmZurueck(); gilt = false; }
    else if (aufProbe && !stehtNoch()) { aufProbe = null; gilt = false; hoereAlt(false); }
    liesFolge();
    const poly = !mono(); if (!poly && REITERFORMEN.find((f) => f.id === s.form)?.poly) s.form = spiel === TIEF ? 'grund' : 'auf';
    // Bis zur ersten Berührung zeigt die Reihe, was im ersten Takt des Bereichs steht: Malen und Drehen gehen von dort aus.
    if (schlagend && !gilt) { const da = reiheDerNoten(spurNoten(), von()); if (da) Object.assign(sw, { malung: da, rate: 16, triole: false }); }
    // Steht das Stück im Bild, gibt es noch keinen Vorschlag.
    const stueck = tauscht(), satzDort = stueck && s.form === 'chorsatz'; chorStill = []; chorGriffe = satzDort ? griffeDerSpur() : null; if (satzDort) rechneVor();
    neuNoten = !spur || stueck ? [] : schlagend ? schlaege() : s.form === 'chorsatz' ? chor() : s.form === 'linie' ? linie() : s.form === 'datei' ? ausDatei() : arpeggio({ ...s, folge: akkorde.map(toeneFuer), teilTicks: teilTicks(), laenge: laenge() });
    const imBild = (x) => ({ start: tickVon(x.start) - von(), dauer: tickVon(x.duration), ton: x.pitch, staerke: x.velocity });
    vorher = spur && !schlagend ? ursprung().map(imBild) : []; bleibend = spur && !schlagend ? gesungen().map(imBild) : [];
    if (griff) probiere();
    plane(); zeige();
  }
  /** Was der Hörer spielt: den Vorschlag, beim Vergleich das, was er ersetzen würde, im Stand samt der gesungenen Zeile. Läuft das Muster, spielt es das Alte selbst; steht der Satz auf Probe im Stück, auch ihn. */
  function plane() {
    const a = spur ? adresseVonSpur(projekt, spur.id) : null, liste = aufProbe ? [] : ort.spielt ? laufAlt ? [] : neuNoten : [...(laufAlt ? vorher : neuNoten), ...bleibend];
    hoerer.setze(gilt && a && liste.length ? { adresse: a, laenge: laengeMuster(), noten: liste.map((n) => ({ ...n, start: n.start + von() })).filter((n) => n.start < laengeMuster()).map((n) => ({ ...n, silbe: wortBei(n.start) })) } : null);
  }

  function zeige() {
    if (!sicht) return;
    const n = taktZahl(), poly = !mono(), voll = wert(studio.name?.bind?.(studio, stimme)) ?? spur?.name ?? '', name = schlagend ? schlagWort(voll) : voll;
    zeigeArt();
    const imStueck = tauscht();
    kreis.zeige({ tonart, gewichte, akkord: gilt && platz >= 0 ? toeneVon(platz) : toeneFuer(akkorde[stelle]) });
    leiterWahl.value = tonart.leiter;
    const gleich = vorschlag && vorschlag.grundton === tonart.grundton && vorschlag.leiter === tonart.leiter;
    vorschlagTaste.hidden = !vorschlag || !!gleich;
    if (vorschlag) { vorschlagTaste.title = `Erkannt: ${tonartName(vorschlag)}${zweiter ? `, auch möglich ${tonartName(zweiter)}` : ''} – aus den Noten des Stücks übernehmen`; vorschlagTaste.setAttribute('aria-label', vorschlagTaste.title); }
    const wieViele = imStueck ? inSpuren(spieler().length) : '', mehr = imStueck ? mehrMitUmschalt() : '';
    kachelListe.forEach((b, i) => {
      const p = speicher[i], toene = toeneVon(i), bildName = akkordName(toene, tonart);
      const zeichen = `${toene.join()}|${bildName}`;
      if (b.dataset.zeichen !== zeichen) {
        b.dataset.zeichen = zeichen; b.replaceChildren(wort(p.toene ? 'eigen' : stufenName(tonart, p.stufe), 'nt-kachelstufe'), wort(bildName, 'nt-kachelname'), klaviaturBild(toene));
      }
      const was = !imStueck ? 'legt ihn in die Folge, mit Umschalt überall' : stehtDa(i) ? `steht in ${taktWort()}` : `tauscht ${taktWort()}${inTakten(takteHier(), false)} ${wieViele}${mehr && `, ${mehr}`}; gedrückt halten: hören`;
      const titel = `${bildName}: ${was}. Das Rad wählt eine andere Stufe`; if (b.title !== titel) { b.title = titel; b.setAttribute('aria-label', `${bildName}, ${was}`); }
      b.setAttribute('aria-pressed', String(i === platz));
    });
    const gewaehlt = speicher[platz] ?? null; artWahl.disabled = !gewaehlt;
    artWahl.value = !gewaehlt || gewaehlt.toene ? '' : String(gewaehlt.art); artWahl.options[ARTEN.length].hidden = !!gewaehlt && !gewaehlt.toene;
    bassSchloss.hidden = !lesung.stimmen.some((x) => x.bass); bassSchloss.setAttribute('aria-pressed', String(haelt()));
    bassSchloss.title = haelt() ? 'Der Bass bleibt beim Tauschen liegen: antippen, dann geht er mit' : 'Der Bass geht beim Tauschen mit: antippen, dann bleibt er liegen';
    zeigeFormen(poly);
    const eigen = eigeneQuelle(), gewuerfelt = eigen && s.form === 'linie', gelesen = eigen && s.form === 'datei', singt = !schlagend && s.form === 'chorsatz';
    zeigeChor(singt); malZeile.hidden = eigen || singt; linienZeile.hidden = !gewuerfelt; datei.zeige(gelesen); folgeZeile.dataset.aus = String(eigen && gilt); folgeZeile.inert = eigen && gilt;
    felder.slice(0, 3).forEach((f) => { f.i.disabled = eigen; f.h.dataset.zu = String(eigen); }); rateWahl.disabled = gelesen;
    linienFelder.forEach((f) => f.zeige()); schlossTasten.forEach((b, i) => b.setAttribute('aria-pressed', String(!!sperren[SCHLOESSER[i][0]])));
    rateWahl.value = `${werk().rate}${werk().triole ? 'T' : ''}`; felder.forEach((f) => f.zeige()); schritte.zeige();
    const namen = akkorde.map(nameVon), vermutet = akkorde.map((x, i) => !gilt && x === ausStueck[i] && x?.sicher === false);
    const teile = `${namen.map((n, i) => `${n}${vermutet[i] ? '?' : ''}${akkorde[i].gemischt ? '…' : ''}`).join('|')}#${strecke}#${beginn(0)}#${teilTicks()}#${laenge()}`;
    if (folgeReihe.dataset.zeichen !== teile) {
      const hatteFokus = folgeReihe.contains(document.activeElement), dicht = akkorde.length > 16; // Dann steht der Name nur dort, wo er wechselt.
      folgeReihe.dataset.zeichen = teile; folgeReihe.dataset.dicht = String(dicht);
      folgeReihe.replaceChildren(...akkorde.map((x, i) => {
        const takt = Math.floor(beginn(i) / TAKT) + 1, b = taste('nt-stelle', `Takt ${takt}, ${namen[i]}${vermutet[i] ? ' (vermutet, die Terz fehlt)' : ''}: antippen, dann einen Akkord wählen`, dicht && i && namen[i] === namen[i - 1] && !x.gemischt && !akkorde[i - 1].gemischt ? '' : `${namen[i]}${x.gemischt ? ' …' : ''}`, () => waehleStelle(i));
        b.setAttribute('role', 'option'); b.setAttribute('aria-selected', String(i >= strecke[0] && i <= strecke[1])); b.tabIndex = i === stelle ? 0 : -1; b.dataset.vermutet = String(vermutet[i]);
        b.style.flexGrow = String((schluss(i) - beginn(i)) / teilTicks());
        b.addEventListener('keydown', (e) => { const d = { ArrowRight: 1, ArrowLeft: -1 }[e.key]; if (d) { e.preventDefault(); e.stopPropagation(); waehleStelle(((d > 0 ? strecke[1] : strecke[0]) + d + akkorde.length) % akkorde.length); } });
        return b;
      }));
      if (hatteFokus) folgeReihe.children[stelle]?.focus({ preventScroll: true });
    }
    rhythmus.value = MALVORLAGEN.find((v) => v.reihe.join() === s.malung.join())?.id ?? '';
    abFeld.h.hidden = takteWahl.hidden = dazu.hidden = imStueck;
    abFeld.i.max = String(Math.max(1, n - (s.takte || n) + 1)); abFeld.i.disabled = abFeld.i.max === '1'; abFeld.h.dataset.zu = String(abFeld.i.disabled); abFeld.zeige();
    takteWahl.value = String(s.takte); dazu.setAttribute('aria-pressed', String(s.modus === 'dazu')); hoeren.setAttribute('aria-pressed', String(s.hoeren));
    vorherTaste.hidden = !gilt || !vorher.length || s.modus !== 'ersetzen'; vorherTaste.setAttribute('aria-pressed', String(laufAlt));
    verwerfen.disabled = !gilt; uebernehmen.disabled = !gilt || !neuNoten.length;
    wurzel.dataset.gilt = String(gilt); wurzel.dataset.stueck = String(imStueck); malKasten.dataset.aus = String(!schlagend && s.form === 'halten');
    faerbe(spur ? familieVon(spur) : null);
    tauschSicht = imStueck; if (!imStueck) schau = -1;
    bildLeinwand.title = schlagend ? '' : imStueck ? 'Einen Takt antippen: wählt seinen Akkord und lässt ihn hören' : 'Antippen: Der Vorschlag spielt einmal durch';
    if (schlagend) zeigeSchlaege();
    else if (imStueck) zeigeStimmen();
    else bild.setze({ alt: vorher, neu: neuNoten, laenge: laenge(), tonart, inLeiter: (x) => inTonart(tonart, x), tonNamen: (x) => tonhoeheName(x, tonart), abTakt, ersetzt: gilt && s.modus === 'ersetzen', bleibt: bleibend, still: chorStill,
      teile: spur && !eigen ? akkorde.map((x, i) => ({ start: i * teilTicks(), dauer: schluss(i) - beginn(i), klassen: new Set(toeneFuer(x).map(klasse)) })) : [] });
    bildLeinwand.setAttribute('aria-label', imStueck ? `Akkorde im Stück: ${namen.join(', ')}` : `${neuNoten.length} vorgeschlagene ${schlagend ? 'Schläge' : 'Noten'} für ${name}`);
    mal.setze(werk().malung);
    if (geschrieben && satz.dataset.art === 'gut' && !spurNoten().some((n) => geschrieben.has(n.id))) { geschrieben = null; satz.dataset.art = ''; }
    if (getauscht && satz.dataset.art === 'gut' && !(getauscht.ort === `${musterId}/${strich()}` && gleicherAkkord(tonart, akkorde[stelle], getauscht.neu))) { getauscht = null; satz.dataset.art = ''; }
    if (!spur) sage('Zuerst eine Spur wählen');
    else if (imStueck) sagStand();
    else if (gilt) sage([name, singt && `${chorStimmen().filter(Boolean).length} Stimmen`.replace(/^1 Stimmen/, 'eine Stimme'), `${neuNoten.length} ${schlagend ? 'Schläge' : 'Noten'}`, gelesen && dateiSatz, laenger() && `Muster wird ${s.takte} Takte lang`, aufProbe && !laufAlt && 'auf Probe im Stück'].filter(Boolean).join(' · ')); else if (satz.dataset.art !== 'gut' && satz.dataset.art !== 'schlecht') sage(`${name} · ${schlagend ? 'Figur' : gewuerfelt ? 'Würfeln' : gelesen ? 'Spur der Datei' : 'Akkord'} antippen`);
    zeigeWandel(); zeichne();
  }
  /** Im Chorsatz stehen die vier Stimmen, wo sonst Rate und Umfang stehen; die Malspur weicht dem Bild. */
  function zeigeChor(ja) {
    chorFeld.hidden = !ja; rateWahl.hidden = ja; felder.slice(0, 3).forEach((f) => { f.h.hidden = ja || (schlagend && f !== felder[2]); });
    felder[3].i.title = ja ? 'Lage: Der ganze Chor singt tiefer oder höher, jede Stimme bleibt in ihrem Umfang' : 'Lage: ganze Oktaven tiefer oder höher, für jede Spur gemerkt; ein Bass beginnt von selbst eine Oktave tiefer';
    if (!ja) return;
    const an = chorStimmen(), zahl = chorMerk.saetze.length, frei = chorFrei.has(spurSchluessel());
    stimmTasten.forEach((b, k) => { const t = `${STIMMEN[k].name}: ${an[k] ? 'singt auf dieser Spur; antippen, dann schweigt er hier' : 'schweigt hier; antippen, dann singt er'}`; if (b.title !== t) { b.title = t; b.setAttribute('aria-label', STIMMEN[k].name); } b.setAttribute('aria-pressed', String(an[k])); });
    const t = gilt ? `Oberstimme ${chorArt % zahl + 1}/${zahl}` : 'Chorsatz hören';
    if (oberWort.textContent !== t) {
      oberWort.textContent = t; oberTaste.replaceChildren(oberZeichen[Number(gilt)], oberWort); oberTaste.setAttribute('aria-label', t);
      oberTaste.title = gilt ? 'Andere Oberstimme: dieselben Akkorde, der Sopran beginnt auf einem anderen Ton' : 'Chorsatz hören: vier Stimmen über diesen Akkorden; geschrieben wird erst mit „Übernehmen“';
    }
    oberTaste.disabled = gilt && zahl < 2;
    chorSchloss.hidden = !chorGriffe; chorSchloss.setAttribute('aria-pressed', String(!frei));
    chorSchloss.title = frei ? 'Der Chor hält lange Töne: antippen, dann singt er im Rhythmus der Spur' : 'Der Chor singt im Rhythmus, der auf der Spur steht: antippen, dann hält er lange Töne';
  }
  function zeigeFormen(poly) {
    formTasten.forEach((b, i) => { const f = REITERFORMEN[i], zu = f.poly && !poly; b.setAttribute('aria-checked', String(!aufbauAn && s.form === f.id)); b.hidden = !!zu || schlagend; b.title = `${f.name}: ${f.hinweis}${WUERFELT.has(f.id) ? '; noch ein Klick würfelt neu' : f.id === 'chorsatz' ? '; noch ein Klick: andere Oberstimme' : f.id === 'datei' && datei.da() ? '; noch ein Klick öffnet eine andere' : ''}`; });
    aufbauTaste.setAttribute('aria-checked', String(aufbauAn));
  }
  /** Töne oder Schläge: Was für die Spur nichts bedeutet, steht nicht da. */
  function zeigeArt() {
    if (wurzel.dataset.art === (schlagend ? 'schlag' : 'ton')) return;
    wurzel.dataset.art = schlagend ? 'schlag' : 'ton';
    for (const e of [spalteTon, spalteAkkord, folgeZeile, rhythmus, ...felder.filter((f) => f !== felder[2]).map((f) => f.h), ...wandelTasten.filter((_, i) => TONWANDEL.has(WANDEL[i][0]))]) e.hidden = schlagend;
    spalteFigur.hidden = schlagKopf.hidden = !schlagend;
    spalteArp.setAttribute('aria-label', schlagend ? 'Rhythmus' : 'Arpeggio');
  }
  function zeigeStimmen() {
    if (!tauschSicht) return;
    const r = schau < 0 || stehtDa(schau) ? null : tauschAuf(schau), mit = gehtMit(), fort = new Set(r ? [...r.weg, ...r.setzen.map((n) => n.id)] : []), a = von(), e = a + laenge(), familien = new Map(lesung.spuren.map((t) => [t.id, familieVon(t)]));
    const kiste = (liste) => liste.flatMap((n) => { const x = Math.max(a, tickVon(n.start)), y = Math.min(e, tickVon(n.start) + tickVon(n.duration)); return y > x ? [{ start: x - a, dauer: y - x, ton: n.pitch, familie: familien.get(n.trackId), vorn: n.trackId === spur.id }] : []; });
    bild.setze({ alt: kiste(lesung.toene.filter((n) => fort.has(n.id))), stimmen: kiste(lesung.toene.filter((n) => !fort.has(n.id))), neu: kiste(r?.setzen ?? []), laenge: laenge(), tonart, inLeiter: (x) => inTonart(tonart, x), tonNamen: (x) => tonhoeheName(x, tonart), abTakt,
      teile: akkorde.map((x, i) => ({ start: i * teilTicks(), dauer: schluss(i) - beginn(i), klassen: new Set(toeneFuer(r && mit[i] ? speicher[schau] : x).map(klasse)) })) });
    [...folgeReihe.children].forEach((b, i) => { const ja = String(ueberall && mit[i]); if (b.dataset.mit !== ja) b.dataset.mit = ja; });
  }
  /** Der ganze Satz im Bild, je Stimme eine Zeile; der Vorschlag steht in der gewählten. */
  function zeigeSchlaege() {
    const zeile = new Map(zeilen.map((z, i) => [z.id, i])), wahl = zeile.get(spur.id) ?? -1;
    let alle = []; try { alle = weg().noten(musterId) ?? []; } catch { /* noch kein Muster */ }
    bild.setze({ zeilen: zeilen.map((z) => z.name), wahl, laenge: laenge(), abTakt, ersetzt: gilt && s.modus === 'ersetzen',
      alt: alle.filter((x) => zeile.has(x.trackId) && imBereich(x)).map((x) => ({ start: tickVon(x.start) - von(), dauer: tickVon(x.duration), ton: zeile.get(x.trackId), staerke: x.velocity })),
      neu: gilt ? neuNoten.map((x) => ({ ...x, ton: wahl })) : [] });
    const da = sw.malung.join();
    figurTasten.forEach((b, i) => b.setAttribute('aria-pressed', String(sw.rate === 16 && !sw.triole && SCHLAGFIGUREN[i].reihe.join() === da)));
    figurKoepfe.forEach((k, i) => { k.dataset.passt = String(i === spalte); });
    zahlFeld.i.max = String(sw.malung.length); zahlFeld.zeige();
  }
  function wandelBereich() {
    const gew = auswahl();
    if (!gew.length) return { noten: spurNoten().filter(imBereich), von: von(), bis: Math.min(laengeMuster(), von() + laenge()), text: `${taktZahl() === 1 || laenge() >= laengeMuster() ? 'Ganze Spur' : laenge() <= TAKT ? `Takt ${abTakt}` : `Takt ${abTakt}–${abTakt + Math.ceil(laenge() / TAKT) - 1}`}` };
    const a = Math.min(...gew.map((x) => tickVon(x.start))), b = Math.max(...gew.map((x) => tickVon(x.start) + tickVon(x.duration)));
    const v = Math.floor(a / TAKT) * TAKT, bis = Math.min(laengeMuster(), Math.max(v + TAKT, Math.ceil(b / TAKT) * TAKT));
    return { noten: gew, von: v, bis, text: `${gew.length} gewählte ${gew.length === 1 ? 'Note' : 'Noten'}` };
  }
  let wandelZeichen = '';
  function zeigeWandel() {
    const w = spur ? wandelBereich() : { noten: [], text: '–' }, leer = !w.noten.length, z = `${w.text}|${w.noten.length}`;
    if (z === wandelZeichen) return;
    wandelZeichen = z; wandelZiel.textContent = w.text.replace(' gewählte', ''); wandelZiel.title = leer ? 'Hier stehen noch keine Noten' : `Umwandeln wirkt auf: ${w.text}`;
    wandelTasten.forEach((b) => { b.disabled = leer; });
  }
  async function fuehreAus(aenderung, gut) {
    try { const r = weg().aendereNoten({ ziel: { muster: musterId }, ...aenderung }); sage(gut, 'gut'); await r?.bestaetigt; } catch (e) { sage(String(e?.message ?? e), 'schlecht'); }
  }
  function wandle(id, w) {
    geschrieben = null; liesProjekt(); if (!spur || !musterId) return;
    const b = wandelBereich(), r = umwandeln(id, b.noten, { von: b.von, bis: b.bis, tonart: istSchlagspur(spur) ? null : tonart, raster: 240, kennung: weg().neueKennung });
    if (r.gesperrt) { sage(r.gesperrt, 'schlecht'); return; }
    if (!r.weg.length && !r.setzen.length) { sage('Daran ändert sich nichts', 'gut'); return; }
    void fuehreAus(r, `${w}: ${b.text}`);
  }
  function schreibe() {
    liesProjekt(); if (!spur || !musterId || !neuNoten.length) return;
    if (aufProbe) { // Er steht schon da und bleibt.
      hoereAlt(false); const zahl = aufProbe.da.length; geschrieben = new Set(aufProbe.da.map((n) => n.id)); aufProbe = null; gilt = false; still(); sage(`${zahl} Noten geschrieben`, 'gut'); rechne(); return;
    }
    const setzen = alsNoten(neuNoten, { spur: spur.id, von: von(), laenge: laenge(), modus: spur.content?.instrument?.noteMode ?? 'gate', kennung: weg().neueKennung });
    const fort = s.modus === 'ersetzen' ? ursprung().map((n) => n.id) : [];
    const mehr = laenger(); gilt = false; still(); geschrieben = new Set(setzen.map((n) => n.id));
    void fuehreAus({ weg: fort, setzen, ...(mehr ? { laengeTicks: laenge() } : {}) },
      `${setzen.length} ${schlagend ? 'Schläge' : 'Noten'} geschrieben${mehr ? ` · Muster auf ${s.takte} Takte verlängert` : ''}`); rechne();
  }

  // ── Bild und Lauf ───────────────────────────────────────────────────────────────────────────────────────────────────
  function zeichne() {
    if (!sicht) return;
    if (!ort.spielt && lief) { lief = false; clearTimeout(haltUhr); haltUhr = setTimeout(() => { if (!lief) nimmZurueck(); }, 200); }
    else if (ort.spielt && ort.klingt && !lief) { lief = true; if (gilt) { rechne(true); return; } }
    if (laufAlt && !aufProbe && altImLauf !== !!ort.spielt) { laufAus(); return; }
    const t = ort.spielt ? (ort.klingt === musterId && Number.isFinite(ort.klingtTick) ? ort.klingtTick : null) : laufTick();
    if (aufbauAn) { aufbau.zeichne(t); return; }
    const imFeld = t !== null && t >= von() && t < von() + laenge();
    hoerer.bild(s.hoeren && gilt ? t : null, bpmVon(projekt));
    const o = imFeld ? t - von() : null;
    bild.zeichne(o, tauschSicht || (gilt && s.hoeren), laufAlt);
    mal.schritt(o === null || (!schlagend && (s.form === 'halten' || s.form === 'chorsatz')) ? -1 : Math.floor(o / rateTicks(werk().rate, werk().triole)) % werk().malung.length);
    const stelleKlingt = o === null || eigeneQuelle() ? -1 : Math.floor(o / teilTicks());
    if (folgeReihe.dataset.klingt !== String(stelleKlingt)) { folgeReihe.dataset.klingt = String(stelleKlingt); [...folgeReihe.children].forEach((e, i) => { e.dataset.klingt = String(i === stelleKlingt); }); kachelListe.forEach((b, i) => { b.dataset.klingt = String(stelleKlingt >= 0 && gleicherAkkord(tonart, speicher[i], akkorde[stelleKlingt])); }); }
    // Der Tonkreis leuchtet mit: die Töne dieser Spur, vorhandene und mitgehörte.
    const jetzt = new Set(hoerer.toene().map(klasse));
    if (t !== null && (laufAlt || !(gilt && s.modus === 'ersetzen'))) for (const n of klangNoten(t)) jetzt.add(klasse(n.pitch));
    const z = [...jetzt].sort().join(); if (z !== klang) { klang = z; kreis.klingt(jetzt); }
  }
  // Im Stand spielt der Vorschlag einmal durch: erst hören, dann nehmen.
  const jeMs = () => bpmVon(projekt) * 960 / 60000;
  const laufTick = () => (laufAb ? von() + laufVon + (performance.now() - laufAb - latenz) * jeMs() : null);
  function laufAn(alt = false) {
    const liste = alt ? vorher : neuNoten; if (ort.spielt || !s.hoeren || !gilt || !liste.length || aufbauAn) return;
    hoerer.still(); hoereAlt(alt);
    laufVon = Math.max(0, Math.min(...liste.map((n) => n.start))); laufAb = performance.now(); zeichne(); if (!laufUhr) laufUhr = requestAnimationFrame(laufBild);
  }
  function laufAus() { if (!laufAb && !laufAlt) return; laufAb = 0; cancelAnimationFrame(laufUhr); laufUhr = 0; hoerer.still(); hoereAlt(false); zeichne(); }
  /** Der Vergleich: Ton und Bild zeigen das Alte, bis jemand zurückschaltet, etwas ändert, startet oder anhält. */
  function hoereAlt(ja) { if (laufAlt === ja) return; laufAlt = ja; altImLauf = !!ort.spielt; vorherTaste.setAttribute('aria-pressed', String(ja)); if (aufProbe) stelleHin(ja ? aufProbe.alt : aufProbe.satz); plane(); }
  function laufBild() { laufUhr = 0; if (!laufAb) return; if (ort.spielt || !gilt || !sicht || laufTick() >= von() + Math.min(laenge(), laengeMuster()) - (latenz + 20) * jeMs()) { laufAus(); return; } zeichne(); laufUhr = requestAnimationFrame(laufBild); }
  let klangListe = null, klangQuelle = null;
  function klangNoten(t) {
    let q = null; try { q = weg().noten(musterId); } catch { return []; }
    if (q !== klangQuelle || klangListe?.spur !== spur?.id) { klangQuelle = q; klangListe = { spur: spur?.id, noten: q.filter((n) => n.trackId === spur?.id).sort((a, b) => tickVon(a.start) - tickVon(b.start)) }; }
    const l = klangListe.noten; let a = 0, b = l.length; while (a < b) { const mi = (a + b) >> 1; if (tickVon(l[mi].start) <= t) a = mi + 1; else b = mi; }
    return l.slice(Math.max(0, a - 6), a).filter((n) => tickVon(n.start) + Math.max(120, tickVon(n.duration)) > t);
  }
  const messer = new ResizeObserver((liste) => { for (const e of liste) { const { width, height } = e.contentRect; if (e.target === bildKasten) bild.groesse(width, height); else mal.groesse(width, height); } zeichne(); });
  messer.observe(bildKasten); messer.observe(malKasten);
  // Hell und dunkel: Die Leinwände lesen ihre Farben aus dem Stilblatt und zeichnen beim Wechsel neu.
  const themaWacht = new MutationObserver(() => { aufbau.farben(); if (sicht) { mal.schritt(-2); rechne(); } });
  themaWacht.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });

  const ab = [];
  let bildUhr = 0;
  const lauf = () => { bildUhr = 0; if (!sicht) return; ort = ortJetzt(); zeichne(); if (ort.spielt && !studio.beiBild) bildUhr = requestAnimationFrame(lauf); };
  let ortMarke = '';
  const beiOrt = () => { if (!sicht) return; ort = ortJetzt(); const z = `${ort.musterId}|${ort.laengeTicks}`; if (z !== ortMarke) { ortMarke = z; rechne(); } if (!bildUhr) bildUhr = requestAnimationFrame(lauf); };
  let projektUhr = 0;
  const beiProjekt = () => { if (!sicht || projektUhr) return; projektUhr = setTimeout(() => { projektUhr = 0; rechne(); }, 60); };
  const an = (ding, h) => { const r = ding?.abonniere?.(h); if (typeof r === 'function') ab.push(r); };
  an(wert(studio.ort)?.abonniere ? wert(studio.ort) : studio.ort, beiOrt); an(weg(), beiProjekt);
  if (studio.beiBild) { const r = studio.beiBild(() => { if (sicht) { ort = ortJetzt(); zeichne(); } }); if (typeof r === 'function') ab.push(r); }
  if (studio.beiStatus) { const uhr = erstelleHoerVersatz(), r = studio.beiStatus((st) => { const l = uhr.melde(st?.audio?.ausgabelatenzMs, st?.audio?.vorratMs); if (l > 0) latenz = l; }); if (typeof r === 'function') ab.push(r); }
  ab.push(tonartBeobachten(() => rechne()));
  function still() { laufAus(); hoerer.still(); aufbau.still(); }
  ab.push(beiAufbauWunsch((b) => { aufbau.nimm(b); if (aufbauAn) rechne(); else aufbauZeigen(true); }));
  if (m.aufbau === true) aufbauZeigen(true);
  const verborgen = () => { if (document.hidden) still(); };
  window.addEventListener('pagehide', still); document.addEventListener('visibilitychange', verborgen);
  // Eine Auswahl im Reiter Noten meldet niemand; der Name des Ziels folgt ihr, solange der Reiter offen ist. Ebenso der Schalter der
  // Kette: Ohne diesen Blick sagte der Aufbau „der nächste Durchlauf“ und schriebe in das Muster, das jetzt folgt.
  let auswahlUhr = 0;
  const siehNach = () => { if (spur) zeigeWandel(); if (aufbauAn && ablaufJetzt() !== ablaufMarke) rechne(); };

  /** Eine andere Spur: Der Vorschlag der vorigen geht aus dem Stück, und was die Hand an ihm gestellt hat, gilt hier nicht. */
  function nimmSpur(nr) {
    if (nr === stimme) return;
    nimmZurueck(); stimme = nr; gilt = false; aufbau.andereSpur(); sperren = {}; basis = []; chorArt = 0; satz.dataset.art = ''; gezielt = eng = false; still();
  }

  return {
    sichtbar(ja, nr) {
      if (!ja) nimmZurueck();
      sicht = !!ja; clearInterval(auswahlUhr);
      if (!sicht) { still(); void sichere(); return null; }
      auswahlUhr = setInterval(siehNach, 400);
      if (Number.isInteger(nr)) nimmSpur(nr);
      rechne(true);
      return stimme;
    },
    /** Rechnet Tonart, Akkorde und Vorschlag für die Spur, bevor jemand den Reiter öffnet. */
    * vorbauen(nr) {
      stueckTonart(projektJetzt()); yield;
      if (sicht) return;
      if (Number.isInteger(nr)) stimme = nr;
      sicht = true; try { rechne(); } finally { sicht = false; }
    },
    auswahl(nr) { if (Number.isInteger(nr)) { nimmSpur(nr); rechne(); } },
    weg() { nimmZurueck(); clearTimeout(haltUhr); sicht = false; still(); window.removeEventListener('pointerup', losgelassen); window.removeEventListener('pointercancel', losgelassen); window.removeEventListener('keydown', umschalt); window.removeEventListener('keyup', umschalt); aufbau.weg(); clearInterval(auswahlUhr); clearTimeout(sicherUhr); clearTimeout(projektUhr); if (ruheUhr) (globalThis.cancelIdleCallback ?? clearTimeout)(ruheUhr); messer.disconnect(); themaWacht.disconnect(); ab.forEach((f) => f()); window.removeEventListener('pagehide', still); document.removeEventListener('visibilitychange', verborgen); wurzel.remove(); },
  };
}

dockReiterAnmelden({ id: 'ideen', name: 'Ideen', symbol: 'ideen', reihe: 30, bauen });
