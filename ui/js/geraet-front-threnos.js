// Die Front des Chors: dieselbe Platte wie die Instrumente (`geraet-instrument.js`), links in der Anzeige drei Zeilen, die
// sagen, was gesungen wird.
//
//   Der Vokal hat fünf Tasten von U bis I, auf jeder die gemessene Klangfarbe der Aufnahme. Ein Griff singt den Vokal;
//   quer gezogen gleitet die Marke stufenlos von einem zum anderen. Fährt der Vokal je Ton zu einem Ziel, zeigt ein Pfeil
//   dorthin.
import { VOKALE, castAus, frauenAnteil, grenzeAus, klangfarbeDb, vokalFarbeDb, vokalWort } from './chor-bilder.js';
import { BANK_HAUPT, BANK_NAMEN, BANK_OHNE, bankGruppen } from './geraet-bild-bank.js';
import { frontAcid } from './geraet-front-acid.js';
import { baueInstrument } from './geraet-instrument.js';
import { adresseVonSpur, musterJetzt } from './geraet-regler.js';
import { runde } from './geraet-katalog.js';
import { baueZeilen, kurve, masse, rgba, stift } from './geraet-zeilen.js';
import { BANK_BILDER, bankVerlauf } from './klangbank-bilder.js';
import { klingt } from './noten-wurf.js';
import { notenName } from './piano-roll.js';
import { neueId, seqNoteAn, seqNoteAus } from './protocol.js';

const klemme = (w, a = 0, b = 1) => Math.min(b, Math.max(a, w));

/** Die Einsatzarten: je eine Tat mit mehreren Werten. */
export const ARTIKULATION = Object.freeze([
  { kennung: 'gehalten', wort: 'Gehalten', satz: 'Gehalten: steht, solange die Note liegt, und klingt weich aus',
    werte: { 'sample.startMode': 1, 'amp.attackSeconds': 0.12, 'amp.sustain': 1, 'amp.releaseSeconds': 2.4 } },
  { kennung: 'kurz', wort: 'Kurz', satz: 'Kurz: im Takt an und aus, für Akkorde im Rhythmus',
    werte: { 'sample.startMode': 2, 'amp.attackSeconds': 0.006, 'amp.sustain': 1, 'amp.releaseSeconds': 0.11 } },
  { kennung: 'einwurf', wort: 'Einwurf', satz: 'Einwurf: ein Stich, der von selbst verklingt',
    werte: { 'sample.startMode': 2, 'amp.attackSeconds': 0.004, 'amp.decaySeconds': 1.1, 'amp.sustain': 0, 'amp.releaseSeconds': 0.4 } },
  { kennung: 'atmend', wort: 'Atmend', satz: 'Atmend: der natürliche Einsatz der Aufnahme, mit Luft davor',
    werte: { 'sample.startMode': 0, 'amp.attackSeconds': 0.01, 'amp.sustain': 1, 'amp.releaseSeconds': 0.9 } },
]);

/** Welche Einsatzart die Werte gerade ergeben (die nächste mit demselben Einsatz). */
export function artikulationVon(lies) {
  const einsatz = Math.round(lies('sample.startMode'));
  if (einsatz === 0) return 'atmend';
  if (einsatz === 1) return 'gehalten';
  return lies('amp.sustain') < 0.5 ? 'einwurf' : 'kurz';
}

/** Der gezeigte Tonraum der Besetzung, C2 bis C6, und der Akkord im leeren Muster (a-Moll, weit gesetzt). */
const TON_VON = 36;
const TON_BIS = 84;
const AKKORD = Object.freeze([45, 57, 60, 64, 69]);
/** Der Aufnahme-Vokal je Taste (`klangbank-bilder.js`). */
const AUFNAHME = Object.freeze({ u: 'oo', o: 'oh', a: 'ah', e: 'eh', i: 'ee' });

/** Die Klangfarbe eines Vokals von 120 Hz bis 7 kHz, ohne Filter. */
function maleVokal(c, vokal, wert, farbe) {
  const s = stift(c);
  if (!s) return;
  const { g, b, h } = s;
  const w = { farbe: vokal, kraft: wert('sample.dynamics'), tiefpass: 20000, resonanz: 0, hochpass: 20, waerme: wert('sample.warmth'), groesse: wert('sample.sizeSemitones') };
  kurve(g, 64, (t) => t * b, (t) => klemme(1 - (klangfarbeDb(120 * (7000 / 120) ** t, w) + 30) / 34) * (h - 2) + 1, farbe, 1.25, h, 0.3);
}

/** Die Hüllkurve einer Einsatzart über 2,4 s; „Kurz“ steht als Folge von Stößen da. */
function maleEinsatz(c, kennung, lies, farbe) {
  const s = stift(c);
  if (!s) return;
  const { g, b, h } = s;
  // Der natürliche Einsatz der Aufnahme schwillt an, bevor er steht; das steckt nicht im Anstieg des Verstärkers.
  const an = Math.max(0.004, lies('amp.attackSeconds')) + (kennung === 'atmend' ? 0.18 : 0);
  const ab = Math.max(0.03, lies('amp.decaySeconds')), halten = lies('amp.sustain'), aus = Math.max(0.02, lies('amp.releaseSeconds'));
  const lang = kennung === 'kurz' ? 0.24 : 1.3, schritt = kennung === 'kurz' ? 0.6 : 9;
  const im = (t) => (t < an ? t / an : halten + (1 - halten) * Math.exp(-3 * (t - an) / ab));
  const pegel = (zeit) => {
    const t = zeit % schritt;
    return t < lang ? im(t) : im(lang) * Math.exp(-3 * (t - lang) / aus);
  };
  kurve(g, Math.round(b), (t) => t * b, (t) => 1 + (1 - klemme(pegel(2.4 * t))) * (h - 2), farbe, 1.25, h, 0.3);
}

/** Die Tasten unter der Besetzung: jeder Halbton gleich breit, damit ein Ton genau unter seinem Anteil liegt. */
function maleKlaviatur(g, je, oben, hoch, n, klingend, f) {
  const dunkel = f.grund[0] + f.grund[1] + f.grund[2] < 384;
  const weiss = dunkel ? rgba(f.licht, 0.5) : 'rgba(255, 255, 255, 0.72)', schwarz = dunkel ? rgba(f.grund, 1) : rgba(f.licht, 0.8);
  g.fillStyle = weiss;
  g.fillRect(0, oben, n * je, hoch);
  for (let i = 0; i < n; i += 1) {
    const halb = (TON_VON + i) % 12, obertaste = [1, 3, 6, 8, 10].includes(halb), an = klingend.includes(TON_VON + i);
    if (an && !obertaste) { g.fillStyle = rgba(f.jetzt, 1); g.fillRect(i * je, oben, je, hoch); }
    g.fillStyle = schwarz;
    // Eine Fuge zwischen zwei Untertasten: unter jeder Obertaste und vor C und F.
    if (obertaste) g.fillRect((i + 0.5) * je - 0.5, oben, 1, hoch);
    else if ((halb === 0 || halb === 5) && i) g.fillRect(i * je - 0.5, oben, 1, hoch);
    if (!obertaste) continue;
    if (an) g.fillStyle = rgba(f.jetzt, 1);
    g.fillRect(i * je + 1, oben, je - 2, hoch * 0.6);
  }
}

/** Wer welche Töne singt: zwei Anteile, die sich an der Grenze ablösen, darunter die Klaviatur mit den klingenden Tönen. */
function maleBesetzung(c, cast, klingend, f, greift) {
  const s = stift(c);
  if (!s) return;
  const { g, b, h } = s;
  const n = TON_BIS - TON_VON + 1, je = b / n, tasten = Math.min(18, h * 0.4), oben = h - tasten - 3;
  const x = (ton) => (ton - TON_VON + 0.5) * je;
  maleKlaviatur(g, je, h - tasten, tasten, n, klingend, f);
  for (const seite of [0, 1]) {
    const anteil = (t) => { const w = frauenAnteil(TON_VON + t * (n - 1), cast); return seite ? w : 1 - w; };
    kurve(g, 120, (t) => t * b, (t) => 1 + (1 - anteil(t)) * (oben - 1), (a) => rgba(f.farbe, a * (seite ? 0.95 : 0.6)), 1.25, oben, seite ? 0.3 : 0.2);
  }
  const gx = klemme(x(grenzeAus(cast)), 5, b - 5), gy = 1 + (oben - 1) / 2;
  // Die Grenze steht als Linie bis auf ihre Taste.
  g.fillStyle = rgba(f.farbe, 0.9);
  g.fillRect(Math.round(gx) - 0.5, 1, 1, h - 1);
  g.beginPath();
  g.arc(gx, gy, greift ? 5.5 : 4.5, 0, 2 * Math.PI);
  g.fillStyle = rgba(f.grund, 1);
  g.fill();
  g.strokeStyle = rgba(f.farbe, 1);
  g.lineWidth = 2;
  g.stroke();
  g.font = '11px "Segoe UI Variable", "Segoe UI", system-ui, sans-serif';
  g.textBaseline = 'middle';
  g.fillStyle = rgba(f.licht, 0.75);
  if (gx > 86) { g.textAlign = 'left'; g.fillText('Männer', 8, gy); }
  if (gx < b - 86) { g.textAlign = 'right'; g.fillText('Frauen', b - 8, gy); }
}

/**
 * Die drei Zeilen links in der Anzeige.
 * @param {HTMLElement} anzeige
 * @param {object} o vom Baustein (`geraet-instrument.js`), dazu `singe(ms)`, `klingend()`
 */
function baueChorfeld(anzeige, o) {
  const s = { signal: o.signal };
  const { zeile, taste, leinwand } = baueZeilen(anzeige, 'gi-chor');

  // ── Vokal ────────────────────────────────────────────────────────────────────────
  const vokale = zeile('Vokal', 'gi-chor-vokale');
  const vTasten = VOKALE.map((v) => ({ v, ...taste(vokale, v.wort, `Vokal ${v.wort}`), verlauf: bankVerlauf(BANK_BILDER.chor[AUFNAHME[v.kennung]].bild) }));
  const marke = leinwand(vokale);
  marke.className = 'gi-chor-marke';
  // ── Einsatz ─────────────────────────────────────────────────────────────────────
  const einsaetze = zeile('Einsatz', 'gi-chor-einsaetze');
  const aTasten = ARTIKULATION.map((a) => {
    const t = { a, ...taste(einsaetze, a.wort, a.satz) };
    t.knopf.addEventListener('click', () => { o.stelle(a.werte); zeige(); o.singe(a.kennung === 'kurz' ? 240 : 1300); }, s);
    return t;
  });
  // ── Besetzung ───────────────────────────────────────────────────────────────────
  const besetzung = zeile('Besetzung', 'gi-chor-besetzung');
  besetzung.setAttribute('role', 'slider');
  besetzung.tabIndex = 0;
  besetzung.setAttribute('aria-valuemin', '-1');
  besetzung.setAttribute('aria-valuemax', '1');
  besetzung.title = 'Grenze zwischen Männern und Frauen: ziehen oder Pfeiltasten';
  const cBesetzung = leinwand(besetzung);

  // Ein Zug auf einer Zeile führt einen Regler über dessen eigenen Knopf (live beim Ziehen, am Ende eine Tat).
  let zug = null;
  function ruesteZug(flaeche, id, ausX, beiKlick) {
    const setze = (e) => {
      const r = flaeche.getBoundingClientRect();
      const k = o.griff(id);
      const w = k.param;
      k.hand.zug(runde(w, klemme(ausX((e.clientX - r.left) / Math.max(1, r.width)), w.min, w.max)));
      zeige();
    };
    flaeche.addEventListener('pointerdown', (e) => {
      // Die Anzeige darunter ist selbst ein Griff; ein Druck auf diese Zeile gehört nur ihr.
      e.stopPropagation();
      if (e.button !== 0 || zug || !o.spurId() || !o.griff(id)) return;
      zug = { id, x: e.clientX, zeiger: e.pointerId, bewegt: false, start: o.wert(id) };
      try { flaeche.setPointerCapture(e.pointerId); } catch { /* der Zeiger ist schon weg */ }
      if (!beiKlick) { zug.bewegt = true; setze(e); o.singe(1600); }
    }, s);
    flaeche.addEventListener('pointermove', (e) => {
      if (zug?.id !== id || e.pointerId !== zug.zeiger) return;
      if (!zug.bewegt) {
        if (Math.abs(e.clientX - zug.x) < 4) return;
        zug.bewegt = true;
        o.singe(2600);
      }
      setze(e);
    }, s);
    const ende = (e, abbruch) => {
      if (zug?.id !== id || e.pointerId !== zug.zeiger) return;
      const { bewegt, start } = zug;
      zug = null;
      if (bewegt && abbruch) { o.griff(id).hand.zug(start); o.griff(id).hand.abbruch(start); }
      else if (bewegt) o.griff(id).hand.ende(o.wert(id));
      else if (!abbruch) beiKlick?.(e);
      zeige();
    };
    flaeche.addEventListener('pointerup', (e) => ende(e, false), s);
    flaeche.addEventListener('pointercancel', (e) => ende(e, true), s);
  }
  // Auf der Vokalzeile liegt die Mitte der ersten Taste bei 0, die der letzten bei 1.
  ruesteZug(vokale, 'sample.color', (x) => (x * 5 - 0.5) / 4, (e) => {
    const r = vokale.getBoundingClientRect();
    waehleVokal(Math.min(4, Math.max(0, Math.floor((e.clientX - r.left) / Math.max(1, r.width) * 5))));
  });
  ruesteZug(besetzung, 'sample.cast', (x) => castAus(TON_VON + x * (TON_BIS - TON_VON + 1) - 0.5), null);
  // Ein gewählter Vokal soll zu hören sein: Führt gerade die Vokalspur, hält der Griff sie an.
  function waehleVokal(i) { o.stelle({ 'sample.color': VOKALE[i].wert, ...(o.wert('sample.vowelSync') >= 0.5 ? { 'sample.vowelSync': 0 } : {}) }); zeige(); o.singe(1300); }
  // Enter und Leertaste lösen einen Klick ohne Zeiger aus; der Zug der Maus hat seinen schon verarbeitet.
  vTasten.forEach((t, i) => t.knopf.addEventListener('click', (e) => { if (e.detail === 0) waehleVokal(i); }, s));
  let castUhr = 0;
  besetzung.addEventListener('keydown', (e) => {
    const weg = { ArrowLeft: 1, ArrowRight: -1, ArrowDown: 1, ArrowUp: -1 }[e.key];
    const k = o.griff('sample.cast');
    if (!weg || !k || e.ctrlKey || e.altKey || e.metaKey) return;
    e.preventDefault();
    e.stopPropagation();
    k.hand.zug(klemme(o.wert('sample.cast') + weg / 45, -1, 1));
    clearTimeout(castUhr);
    castUhr = setTimeout(() => k.hand.ende(o.wert('sample.cast')), 350);
    zeige();
  }, s);

  // ── Zeichnen: nur, was sich geändert hat ────────────────────────────────────────
  const gemalt = new Map();
  const neu = (was, schluessel) => { if (gemalt.get(was) === schluessel) return false; gemalt.set(was, schluessel); return true; };
  function maleMarke(f) {
    const farbe = o.wert('sample.color'), ziel = o.wert('sample.colorTarget'), faehrt = o.wert('sample.colorSeconds') > 0.02 && Math.abs(ziel - farbe) > 0.02;
    if (!neu('marke', [farbe, faehrt ? ziel : '', f.farbe, masse(marke, zeige).b, zug?.id === 'sample.color'].join())) return;
    const st = stift(marke);
    if (!st) return;
    const { g, b, h } = st, x = (w) => b * (0.1 + 0.8 * w), y = h - 6;
    g.strokeStyle = g.fillStyle = rgba(f.farbe, 1);
    g.lineWidth = 1.5;
    if (faehrt) {
      const r = ziel > farbe ? 1 : -1;
      g.beginPath();
      g.moveTo(x(farbe), y);
      g.lineTo(x(ziel) - 5 * r, y);
      g.stroke();
      g.beginPath();
      g.moveTo(x(ziel), y);
      g.lineTo(x(ziel) - 7 * r, y - 3.5);
      g.lineTo(x(ziel) - 7 * r, y + 3.5);
      g.fill();
    }
    g.beginPath();
    g.arc(x(farbe), y, zug?.id === 'sample.color' ? 5.5 : 4.5, 0, 2 * Math.PI);
    g.fillStyle = rgba(f.grund, 1);
    g.fill();
    g.lineWidth = 2;
    g.stroke();
  }
  const mass = (c) => { const m = masse(c, zeige); return `${m.b}x${m.h}`; };
  function maleTasten(f) {
    const farbe = o.wert('sample.color'), nah = Math.round(farbe * 4), genau = Math.abs(farbe * 4 - nah) < 0.12;
    const klang = ['sample.dynamics', 'sample.warmth', 'sample.sizeSemitones'].map(o.wert).join();
    const mal = (an) => (a) => (an ? rgba(f.farbe, a) : rgba(f.licht, a === 1 ? 0.42 : a * 0.21));
    vTasten.forEach((t, i) => {
      const an = i === nah && genau;
      t.knopf.setAttribute('aria-pressed', String(an));
      if (neu(t, [an, klang, f.farbe, f.licht, mass(t.leinwand)].join())) maleVokal(t.leinwand, t.v.wert, o.wert, mal(an));
    });
    const art = artikulationVon(o.wert), zeiten = ['amp.attackSeconds', 'amp.decaySeconds', 'amp.sustain', 'amp.releaseSeconds'].map(o.wert).join();
    for (const t of aTasten) {
      const an = t.a.kennung === art;
      t.knopf.setAttribute('aria-pressed', String(an));
      const lies = (id) => (an ? o.wert(id) : t.a.werte[id] ?? 1);
      if (neu(t, [an, an ? zeiten : '', f.farbe, f.licht, mass(t.leinwand)].join())) maleEinsatz(t.leinwand, t.a.kennung, lies, mal(an));
    }
  }
  function maleLage(f) {
    const cast = o.wert('sample.cast'), toene = o.klingend(), greift = zug?.id === 'sample.cast';
    if (!neu('lage', [cast, toene, f.farbe, greift, mass(cBesetzung)].join('|'))) return;
    maleBesetzung(cBesetzung, cast, toene, f, greift);
    const g = Math.round(grenzeAus(cast));
    besetzung.setAttribute('aria-valuenow', cast.toFixed(2));
    besetzung.setAttribute('aria-valuetext', g <= TON_VON ? 'nur Frauen' : g > TON_BIS ? 'nur Männer' : `Männer bis ${notenName(g)}, darüber Frauen`);
  }
  function zeige() {
    const f = o.farben();
    maleTasten(f);
    maleMarke(f);
    maleLage(f);
    vokale.setAttribute('aria-label', `Vokal: ${vokalWort(o.wert('sample.color'))}`);
  }
  return {
    zeige,
    /** Mit jedem Klangbild der Engine: Die klingenden Töne wandern über die Klaviatur. */
    lauf: () => maleLage(o.farben()),
    verlauf: () => vTasten[Math.round(o.wert('sample.color') * 4)]?.verlauf ?? null,
  };
}

const M = bankGruppen({ farbe: (wert) => { const v = wert('sample.color'); return { ton: 55, db: (hz, kraft) => vokalFarbeDb(hz, v, kraft) }; } });
/** Die vier Vokale der Vokalspur. */
const SPURVOKALE = Object.freeze(['sample.vowel1', 'sample.vowel2', 'sample.vowel3', 'sample.vowel4']);
const spurAn = (w) => Math.round(w('sample.vowelSync')) > 0;
/** Solange die Vokalspur singt, führt sie den Vokal; Regler, Ziel und Fahrt warten. */
const fuehrtSpur = (w) => (spurAn(w) ? 'Die Vokalspur führt den Vokal.' : '');
/** Der Plan des Chors: links Vokal, Einsatz und Besetzung, daneben je Reglergruppe ein Modul (`geraet-bild-bank.js`). */
export const THRENOS_PLAN = Object.freeze({
  kennung: 'threnos', modell: 'bank', hub: 'filter.envOctaves', haupt: BANK_HAUPT,
  // Oben, was wer singt, unten, wie es gespielt wird und hinausgeht: zwei gleich breite Reihen, sonst fehlt der Platz links im Feld.
  wand: ['klang', [['vokal', 'vokalspur', 'spieler'], ['spiel', 'verlauf', 'vibrato', 'ausgang']]],
  gruppen: [
    { kennung: 'vokal', name: 'Vokal', symbol: 'vokalfahrt', bild: 'vokalweg', schalter: 'sample.syllable',
      regler: ['sample.color', 'sample.colorTarget', 'sample.colorSeconds', 'sample.velocityColor', 'sample.syllableLevel'],
      r: { von: 'sample.color', ziel: 'sample.colorTarget', dauer: 'sample.colorSeconds', faerbt: 'sample.velocityColor', silbe: 'sample.syllable', silbenpegel: 'sample.syllableLevel' } },
    { kennung: 'vokalspur', name: 'Vokalspur', symbol: 'takt', bild: 'vokalspur', schalter: 'sample.vowelSync', regler: [...SPURVOKALE],
      r: { takt: 'sample.vowelSync', vokale: SPURVOKALE, von: 'sample.color' } },
    { ...M.klang, bild: 'chorfilter', regler: [...M.klang.regler, 'sample.air'], r: { ...M.klang.r, luft: 'sample.air' } }, { ...M.verlauf, schalter: undefined }, { ...M.spieler, name: 'Sänger' }, M.spiel, M.vibrato,
  ],
  namen: { ...BANK_NAMEN, 'sample.players': 'Sänger', 'sample.color': 'Vokal', 'sample.colorTarget': 'Ziel', 'sample.colorSeconds': 'Fahrt', 'sample.velocityColor': 'Anschlag', 'sample.syllableLevel': 'Silbe',
    'sample.vowel1': '1.', 'sample.vowel2': '2.', 'sample.vowel3': '3.', 'sample.vowel4': '4.' },
  // Der Ton beginnt mit dem Vokal oder mit einem Konsonanten davor. Die Vokalspur nennt, wie lange ein Vokal klingt.
  stufenJe: { 'sample.syllable': { ohne: ['singlang'], H: ['singatem', 'H'], T: ['anschlag', 'T'], M: ['singlang', 'M'] },
    'sample.vowelSync': { off: ['sprung'], ...Object.fromEntries(['1/16', '1/8', '1/4', '1/2', '1/1'].map((n) => [n, ['tempo', n]])) } },
  ruht: { 'sample.syllableLevel': (w) => (Math.round(w('sample.syllable')) > 0 ? '' : 'Wirkt mit „H“, „T“ oder „M“.'),
    'sample.color': fuehrtSpur, 'sample.colorTarget': fuehrtSpur, 'sample.colorSeconds': fuehrtSpur,
    ...Object.fromEntries(SPURVOKALE.map((id) => [id, (w) => (spurAn(w) ? '' : 'Wirkt, sobald die Vokalspur läuft.')])) },
  // Der Chor spielt den Chor; Geige, Blech und Klavier sind eigene Geräte. Der Einsatz steht als Tasten da, und eigene
  // Aufnahmen für das Loslassen hat seine Bank nicht.
  ohne: ['sample.bank', 'sample.startMode', 'sample.hit', 'sample.releaseLayer', 'sample.choke', ...BANK_OHNE],
  still: ['sample.cast'],
  worte: { 'sample.color': vokalWort, 'sample.colorTarget': vokalWort, ...Object.fromEntries(SPURVOKALE.map((id) => [id, vokalWort])) },
});

/**
 * Die Front des Chors.
 * @param {HTMLElement} huelle
 * @param {object} ctx wie `frontAcid`
 */
export function frontThrenos(huelle, ctx) {
  const { sende = () => {}, schreibweg, ort } = ctx;
  let singt = null;
  const still = () => {
    if (!singt) return;
    clearTimeout(singt.uhr);
    for (const t of singt.toene) { const b = seqNoteAus(neueId(), singt.a.stimme, t.note, t.nr, singt.a.seqDeck); if (!singt.a.seqDeck) b.seqDeck = null; sende(b); }
    singt = null;
  };
  const front = frontAcid(huelle, ctx, {
    klasse: 'gf-threnos',
    regler(platz, hilfen) {
      const meine = (id) => (schreibweg?.noten?.(id) ?? []).filter((n) => n.trackId === hilfen.spurId());
      /** Im Stand: der erste Akkord des Musters, `ms` lang. Ein neuer Griff löst den alten ab. */
      function singe(ms) {
        if (ort?.aktuell?.()?.laeuft) return;
        const p = schreibweg?.projekt?.();
        const a = adresseVonSpur(p, hilfen.spurId());
        if (!a) return;
        still();
        const noten = meine(musterJetzt(ort, p).id);
        const ab = noten.reduce((m, n) => Math.min(m, n.start.tick), Infinity);
        const akkord = noten.length ? [...new Set(noten.filter((n) => n.start.tick === ab).map((n) => n.pitch))].slice(0, 6) : AKKORD;
        const toene = akkord.map((note, i) => ({ note, nr: 7100 + i }));
        for (const t of toene) { const b = seqNoteAn(neueId(), a.stimme, t.note, 100, t.nr, a.seqDeck); if (!a.seqDeck) b.seqDeck = null; sende(b); }
        singt = { a, toene, uhr: setTimeout(still, ms) };
      }
      /** Die Töne, die gerade klingen. */
      function klingend() {
        const o = ort?.aktuell?.();
        if (!o?.laeuft) return singt ? singt.toene.map((t) => t.note) : [];
        const id = o.klingt ?? o.musterId, tick = o.klingtTick ?? o.tick, saat = schreibweg?.projekt?.()?.patterns?.find((m) => m.id === id)?.groove?.seed ?? 0;
        // Die Runde des klingenden Musters: `runde` gibt es nur, solange genau dieses offen ist, in der Kette klingt oft ein anderes.
        const runde = o.klingtRunde ?? o.runde, dran = (n) => !Number.isInteger(runde) || klingt(n, saat, runde);
        return id ? meine(id).filter((n) => n.start.tick <= tick && tick < n.start.tick + (n.duration?.tick ?? 0) && dran(n)).map((n) => n.pitch) : [];
      }
      return baueInstrument(platz, ctx, { ...THRENOS_PLAN, feld: (anzeige, o) => baueChorfeld(anzeige, { ...o, singe, klingend }) }, hilfen);
    },
  });
  const zerstoere = front.zerstoere?.bind(front);
  return { ...front, zerstoere() { still(); zerstoere?.(); } };
}
