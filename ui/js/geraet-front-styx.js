// Die Front von Styx, dem Gerät für Übergänge: dieselbe Platte wie die Instrumente (`geraet-instrument.js`).
//
//   Die Rollen sind sechs Tasten mit der Fahrt, die jede gerade spielt: Fläche der Pegel, Linie Filter oder Ton. Ein Griff
//   wählt sie und spielt sie im Stand an. Der Punkt oben rechts sagt, ob die Rolle beim Übergang mitspielt.
import { hoerVersatz } from './abgriff.js';
import {
  anspielen, geraetWerteAus, liveWert, musterJetzt, rolleZuSpur, spurWert, stimmeVonSpur, werteLokal,
} from './geraet-regler.js';
import { fahrtBei, hzZuX } from './geraet-klangbild.js';
import { baueInstrument, rollenSpeicher } from './geraet-instrument.js';
import { meldezeile } from './geraet-front-trommel.js';
import './geraet-bild-styx.js';
import { tickVon } from './geraet-noten.js';
import { baueZeilen, kurve, masse, rgba, stift } from './geraet-zeilen.js';
import { bpmVon } from './muster-tempo.js';
import { neueId, stimmwahl } from './protocol.js';
import {
  DAUER_STUFEN, PULS_STUFEN, TAKT_TICKS, UEBERGANG_ROLLEN, UEBERGANG_VORGABE, dauerWerte, sekundenFuer, setzeUebergang, taktName, umkehren,
} from './spielhilfe-uebergang.js';
import { symbol } from './symbole.js';

const klemme = (w, a = 0, b = 1) => Math.min(b, Math.max(a, w));

/** Das Symbol jeder Rolle (`symbole.js`). */
export const STYX_ROLLENBILD = Object.freeze({
  riser: 'fxriser', down: 'fxdown', sweep: 'fxsweep', tonriser: 'fxtonriser', drop: 'fxdrop', impact: 'fximpact',
});

const ANSPIELNOTE = Object.freeze({ riser: 60, down: 60, sweep: 60, tonriser: 67, drop: 33, impact: 33 });

const NAMEN = Object.freeze({
  'styx.hand': 'Hand', 'styx.timeSeconds': 'Dauer', 'styx.curve': 'Kurve', 'styx.velocityAmount': 'Anschlag', 'styx.width': 'Breite', 'styx.driveDb': 'Drive',
  'filter.startHz': 'Von', 'filter.endHz': 'Bis', 'filter.keyTrack': 'Tonfolge',
  'amp.startDb': 'Start', 'amp.endDb': 'Ende', 'amp.tailSeconds': 'Fahne', 'amp.tailDamp': 'Dunkel', 'mod.depth': 'Tiefe', 'mod.divStart': 'Von',
  'mod.divEnd': 'Bis', 'mod.rateStartHz': 'Von', 'mod.rateEndHz': 'Bis', 'tone.startSemitones': 'Anlauf\u2060\u2060\u2060', 'tone.detuneCents': 'Cent',
  'hit.driveDb': 'Drive', 'hit.level': 'Schlag', 'hit.pitchSeconds': 'Fallzeit', 'noise.attackSeconds': 'Anstieg', pegelDb: 'Pegel',
});
const STUFEN = Object.freeze({ ramp: ['kurve'], arc: ['fxsweep'], lp12: ['tiefpass'], bp12: ['bandpass'], hp12: ['hochpass'] });
const IM_TAKT = Object.freeze({ 'styx.timeSeconds': 'styx.timeBars', 'mod.rateStartHz': 'mod.divStart', 'mod.rateEndHz': 'mod.divEnd' });
const gemeinsam = { kennung: 'styx', modell: 'styx', stufeBild: STUFEN, namen: NAMEN, eineReihe: true };

// Je Gruppe ein Bild (`geraet-bild-styx.js`); `r` nennt, welcher Regler darin welche Rolle spielt.
const PEGEL = Object.freeze({ kennung: 'pegel', name: 'Pegel', symbol: 'huellkurve', bild: 'fahrtpegel',
  r: { form: 'styx.shape', start: 'amp.startDb', ende: 'amp.endDb', einsatz: 'amp.attackSeconds', fahne: 'amp.tailSeconds', dunkel: 'amp.tailDamp', anschlag: 'styx.velocityAmount' },
  regler: ['amp.attackSeconds', 'amp.startDb', 'amp.endDb', 'amp.tailSeconds', 'amp.tailDamp', 'styx.velocityAmount'] });
const PULS = Object.freeze({ kennung: 'puls', name: 'Puls', symbol: 'puls', bild: 'fahrtpuls',
  r: { form: 'styx.shape', tiefe: 'mod.depth', von: 'mod.rateStartHz', bis: 'mod.rateEndHz', taktVon: 'mod.divStart', taktBis: 'mod.divEnd' },
  tempo: { paare: [['mod.rateStartHz', 'mod.divStart'], ['mod.rateEndHz', 'mod.divEnd']], je: PULS_STUFEN },
  regler: ['mod.depth', 'mod.rateStartHz', 'mod.divStart', 'mod.rateEndHz', 'mod.divEnd'] });
const AUSGANG = Object.freeze({ kennung: 'ausgang', name: 'Ausgang', symbol: 'ausgang', regler: ['raum', 'pegelDb'] });
const filter = (klangart, r, regler, schalter) => Object.freeze({ kennung: 'filter', name: 'Filter', symbol: 'tiefpass', bild: 'fahrtfilter', ...(schalter ? { schalter } : {}),
  r: { klangart, von: 'filter.startHz', bis: 'filter.endHz', reso: 'filter.resonance', tief: 'filter.lowCutHz', ...r }, regler: ['filter.startHz', 'filter.endHz', 'filter.resonance', 'filter.lowCutHz', ...regler] });

/** Die Regler je Klangart in der Folge des Klangwegs, jede Gruppe mit ihrem Bild. */
export const STYX_PLAN = Object.freeze({
  fxsweep: Object.freeze({ ...gemeinsam, takt: IM_TAKT, still: ['styx.timeBars'],
    gruppen: [
      { kennung: 'fahrt', name: 'Fahrt', symbol: 'kurve', schalter: 'styx.shape', bild: 'fahrtweg', r: { form: 'styx.shape', hand: 'styx.hand', hub: 4 }, regler: ['styx.timeSeconds', 'styx.curve', 'styx.hand'] },
      filter('fxsweep', { art: 'filter.mode', folge: 'filter.keyTrack', hand: 'styx.hand', pole: 3 }, ['filter.keyTrack'], 'filter.mode'),
      PEGEL, PULS,
      { kennung: 'klang', name: 'Rauschen', symbol: 'rauschen', bild: 'rauschklang', r: { farbe: 'noise.color', drive: 'styx.driveDb', breite: 'styx.width' }, regler: ['noise.color', 'styx.driveDb', 'styx.width'] },
      AUSGANG,
    ] }),
  fxtone: Object.freeze({ ...gemeinsam, takt: IM_TAKT, still: ['styx.timeBars'],
    gruppen: [
      { kennung: 'fahrt', name: 'Fahrt', symbol: 'kurve', bild: 'fahrtweg', r: { ton: 'tone.startSemitones', hand: 'styx.hand', hub: 2 }, regler: ['tone.startSemitones', 'styx.timeSeconds', 'styx.curve', 'styx.hand'] },
      { kennung: 'stimmen', name: 'Stimmen', symbol: 'saege', bild: 'tonstimmen', r: { welle: 'tone.wave', stimmen: 'tone.spread', cent: 'tone.detuneCents' }, regler: ['tone.wave', 'tone.spread', 'tone.detuneCents'] },
      filter('fxtone', { hand: 'styx.hand', pole: 2 }, []),
      PEGEL, PULS,
      { kennung: 'klang', name: 'Bühne', symbol: 'breite', bild: 'rauschklang', r: { welle: 'tone.wave', stimmen: 'tone.spread', cent: 'tone.detuneCents', drive: 'styx.driveDb', breite: 'styx.width' }, regler: ['styx.driveDb', 'styx.width'] },
      AUSGANG,
    ] }),
  fximpact: Object.freeze({ ...gemeinsam,
    gruppen: [
      { kennung: 'schlag', name: 'Schlag', symbol: 'fximpact', bild: 'einschlag', r: { pegel: 'hit.level', fall: 'hit.pitchSemitones', fallzeit: 'hit.pitchSeconds', ausklang: 'hit.decaySeconds' },
        regler: ['hit.level', 'hit.decaySeconds', 'hit.pitchSemitones', 'hit.pitchSeconds'] },
      { kennung: 'aufprall', name: 'Aufprall', symbol: 'anschlag', bild: 'aufprall',
        r: { pegel: 'hit.level', fall: 'hit.pitchSemitones', fallzeit: 'hit.pitchSeconds', ausklang: 'hit.decaySeconds', koerper: 'hit.body', klick: 'hit.click', drive: 'hit.driveDb', anschlag: 'styx.velocityAmount' },
        regler: ['hit.body', 'hit.click', 'hit.driveDb', 'styx.velocityAmount'] },
      { kennung: 'fahne', name: 'Fahne', symbol: 'rauschen', bild: 'fahne', r: { rauschen: 'noise.level', farbe: 'noise.color', einsatz: 'noise.attackSeconds', lang: 'styx.timeSeconds' },
        regler: ['noise.level', 'noise.color', 'noise.attackSeconds', 'styx.timeSeconds', 'styx.curve'] },
      filter('fximpact', { pole: 3 }, []),
      { kennung: 'klang', name: 'Bühne', symbol: 'breite', bild: 'rauschklang', r: { farbe: 'noise.color', breite: 'styx.width' }, regler: ['styx.width'] },
      AUSGANG,
    ] }),
});

/** Die Fahrt einer Rolle auf ihrer Taste: der Pegel als Fläche, Filter oder Ton als Linie; beim Einschlag der Schlag. */
export function rollenBild(klangart, wert, n = 60) {
  const schlag = klangart === 'fximpact', dauer = Math.max(0.01, wert('styx.timeSeconds'));
  const weit = schlag ? Math.max(0.3, Math.min(dauer, 2.6 * wert('hit.decaySeconds'))) : dauer * 1.16;
  return Array.from({ length: n + 1 }, (_, i) => {
    const t = weit * i / n, w = fahrtBei(klangart, wert, t);
    const pegel = klemme((w.db + 48) / 48);
    return {
      pegel: schlag ? Math.max(wert('hit.level') * Math.exp(-3 * t / Math.max(0.02, wert('hit.decaySeconds'))), 0.6 * wert('noise.level') * pegel) : pegel,
      linie: w.nach > 1 ? null : w.ton === null ? klemme(hzZuX(w.hz)) : 0.5 + w.ton / 96,
    };
  });
}

/** Die Takte, die der Streifen zeigt: höchstens sechzehn, in Blöcken, mit dem Takt `bezug` (ab 0) darin. */
export function taktBlick(takte, bezug) {
  const zahl = Math.min(16, Math.max(1, takte));
  return { ab: Math.min(Math.max(0, takte - zahl), Math.floor(Math.max(0, bezug) / 16) * 16), zahl };
}

/**
 * Die drei Zeilen links in der Anzeige.
 * @param {HTMLElement} anzeige
 * @param {object} o vom Baustein, dazu die Wege der Front
 */
function baueUebergangsfeld(anzeige, o) {
  const s = { signal: o.signal };
  const { zeile, taste, leinwand } = baueZeilen(anzeige, 'gi-styx');

  // ── Rolle ───────────────────────────────────────────────────────────────────────
  // Wer beim Übergang mitspielt, gilt für alle Rollen: Jede hat ihr eigenes Feld, und beim Zeigen steht dort der Stand von jetzt.
  const dabeiZeigen = [];
  const rollen = zeile('Rolle', 'gi-styx-rollen');
  const rTasten = o.rollen.map((r) => {
    const platz = document.createElement('div');
    platz.className = 'gi-styx-rolle';
    rollen.append(platz);
    const t = { r, ...taste(platz, r.anzeigename, r.spur ? r.anzeigename : `${r.anzeigename}: ohne Spur`) };
    t.knopf.disabled = !r.spur;
    t.knopf.dataset.rolle = r.rolle;
    t.knopf.setAttribute('aria-pressed', String(r === o.gewaehlt));
    t.knopf.addEventListener('click', () => o.waehle(r, true), s);
    if (UEBERGANG_ROLLEN[r.rolle] && r.spur) {
      const punkt = document.createElement('button');
      punkt.type = 'button';
      punkt.className = 'gi-styx-dabei';
      const zeigt = () => {
        const an = o.dabei.has(r.rolle);
        if (punkt.getAttribute('aria-pressed') === String(an)) return;
        punkt.setAttribute('aria-pressed', String(an));
        punkt.setAttribute('aria-label', punkt.title = `${r.anzeigename} spielt beim Übergang ${an ? 'mit' : 'nicht mit'}`);
      };
      punkt.addEventListener('click', () => { if (!o.dabei.delete(r.rolle)) o.dabei.add(r.rolle); zeigt(); o.wache(); }, s);
      zeigt();
      dabeiZeigen.push(zeigt);
      platz.append(punkt);
    }
    return t;
  });

  // ── Länge ───────────────────────────────────────────────────────────────────────
  const laenge = zeile('Länge', 'gi-styx-laenge');
  const dTasten = DAUER_STUFEN.slice(1).map((takte, i) => {
    const t = { takte, stufe: i + 1, ...taste(laenge, taktName(takte), `${taktName(takte)} ${takte <= 1 ? 'Takt' : 'Takte'}`, { ohneBild: true }) };
    t.knopf.style.setProperty('--lang', String((i + 1) / 7));
    t.knopf.addEventListener('click', () => o.setzeDauer(t.stufe), s);
    return t;
  });
  const dreh = taste(laenge, '', 'Umkehren: Anfang und Ende der Fahrt tauschen', { ohneBild: true }).knopf;
  dreh.append(symbol('umkehren', 16));
  dreh.addEventListener('click', () => o.kehreUm(), s);

  // ── Übergang ────────────────────────────────────────────────────────────────────
  const strecke = zeile('Übergang', 'gi-styx-strecke');
  strecke.tabIndex = 0;
  strecke.title = 'Von Takt zu Takt ziehen setzt einen Übergang; Enter setzt ihn an der Marke';
  const cStrecke = leinwand(strecke);
  let zug = null, zeigt = null, fest = null;
  const blick = () => { const takte = o.takte(); return taktBlick(takte, fest ?? o.kopf() ?? 0); };
  const amTakt = (e) => { const r = cStrecke.getBoundingClientRect(), b = blick(); return b.ab + klemme((e.clientX - r.left) / Math.max(1, r.width)) * b.zahl; };
  /** Der Übergang, der zu einem Klick gehört: Er endet auf der nächsten Taktlinie und ist so lang wie die Fahrt. */
  const zuTakt = (t) => { const bis = klemme(Math.ceil(t + 1e-6), 1, o.takte()); return { von: Math.max(0, bis - o.fahrtTakte()), bis }; };
  strecke.addEventListener('pointerdown', (e) => {
    e.stopPropagation();
    if (e.button !== 0 || zug) return;
    e.preventDefault();
    strecke.focus({ preventScroll: true });
    try { strecke.setPointerCapture(e.pointerId); } catch { /* der Zeiger ist schon weg */ }
    fest = blick().ab;
    zug = { zeiger: e.pointerId, x: e.clientX, anker: Math.round(amTakt(e)), bewegt: false };
    zeigt = zuTakt(amTakt(e));
    o.wache();
  }, s);
  strecke.addEventListener('pointermove', (e) => {
    if (!zug) { zeigt = zuTakt(amTakt(e)); o.wache(); return; }
    if (e.pointerId !== zug.zeiger || (!zug.bewegt && Math.abs(e.clientX - zug.x) < 4)) return;
    zug.bewegt = true;
    const hier = Math.round(amTakt(e)), von = Math.min(zug.anker, hier), bis = Math.max(zug.anker, hier);
    zeigt = von === bis ? null : { von, bis };
    o.wache();
  }, s);
  strecke.addEventListener('pointerup', (e) => {
    if (!zug || e.pointerId !== zug.zeiger) return;
    zug = null;
    fest = null;
    if (zeigt) o.setze(zeigt.von, zeigt.bis);
    o.wache();
  }, s);
  strecke.addEventListener('pointercancel', () => { zug = null; fest = null; zeigt = null; o.wache(); }, s);
  strecke.addEventListener('pointerleave', () => { if (!zug) { zeigt = null; o.wache(); } }, s);
  strecke.addEventListener('wheel', (e) => {
    if (e.ctrlKey || o.takte() <= 16) return;
    e.preventDefault();
    e.stopPropagation();
    fest = klemme(blick().ab + 16 * Math.sign(e.deltaY || e.deltaX), 0, o.takte() - 1);
    zeigt = null;
    o.wache();
  }, { signal: o.signal, passive: false });
  strecke.addEventListener('keydown', (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const weg = { ArrowLeft: -1, ArrowRight: 1 }[e.key], jetzt = zeigt ?? zuTakt((o.kopf() ?? 0) + 0.5);
    if (e.key === 'Enter' || e.key === ' ') o.setze(jetzt.von, jetzt.bis);
    else if (weg && e.shiftKey) zeigt = { von: klemme(jetzt.von + weg, 0, jetzt.bis - 1), bis: jetzt.bis };
    else if (weg) { const bis = klemme(jetzt.bis + weg, 1, o.takte()); zeigt = { von: Math.max(0, bis - (jetzt.bis - jetzt.von)), bis }; }
    else return;
    if (zeigt) fest = zeigt.bis - 1;
    e.preventDefault();
    e.stopPropagation();
    o.wache();
  }, s);

  function maleStrecke(f) {
    const b = blick(), kopf = o.kopf(), noten = o.noten(), m = masse(cStrecke, zeige);
    const schluessel = [b.ab, b.zahl, o.takte(), zeigt?.von, zeigt?.bis, noten.stand, kopf === null ? '' : Math.floor(kopf * 16), f.farbe, f.licht, [...o.dabei], m.b, m.h].join('|');
    if (!neu('strecke', schluessel)) return;
    const st = stift(cStrecke);
    if (!st) return;
    const { g, b: breit, h } = st, je = breit / b.zahl, boden = h - 14, x = (t) => (t - b.ab) * je;
    g.font = '11px "Bahnschrift", "Segoe UI", system-ui, sans-serif';
    g.textBaseline = 'alphabetic';
    const jede = je >= 24 ? 1 : je >= 12 ? 2 : 4;
    for (let t = b.ab; t < b.ab + b.zahl; t += 1) {
      g.fillStyle = t % 4 ? f.gitter.fein : f.gitter.stark;
      g.fillRect(Math.round(x(t)), 0, 1, boden);
      if ((t - b.ab) % jede === 0) { g.fillStyle = f.gitter.schrift; g.fillText(String(t + 1), Math.round(x(t)) + 3, h - 3); }
    }
    const spuren = o.rollen.length, zeileH = boden / spuren;
    if (zeigt) {
      // Der Anlauf als Rampe bis auf die Taktlinie, der Einschlag als Linie darauf.
      g.beginPath();
      g.moveTo(x(zeigt.von), boden);
      g.lineTo(x(zeigt.bis), 2);
      g.lineTo(x(zeigt.bis), boden);
      g.closePath();
      g.fillStyle = rgba(f.farbe, zug ? 0.3 : 0.24);
      g.fill();
      g.fillStyle = rgba(f.farbe, zug ? 1 : 0.7);
      g.fillRect(Math.round(x(zeigt.bis)) - 1, 0, 2, boden);
    }
    for (const n of noten.liste) {
      if (n.bis <= b.ab || n.von >= b.ab + b.zahl) continue;
      const von = Math.max(0, x(n.von)), bis = Math.min(breit, x(n.bis));
      g.fillStyle = n.rolle === o.gewaehlt.rolle ? rgba(f.farbe, 1) : rgba(f.licht, 0.5);
      g.fillRect(von, Math.round((n.zeile + 0.5) * zeileH) - 1, Math.max(3, bis - von - 1), 2);
    }
    if (kopf !== null && kopf >= b.ab && kopf < b.ab + b.zahl) { g.fillStyle = rgba(f.jetzt, 1); g.fillRect(Math.round(x(kopf)), 0, 1, boden); }
  }

  // ── Zeichnen: nur, was sich geändert hat ─────────────────────────────────────────
  const gemalt = new Map();
  const neu = (was, schluessel) => { if (gemalt.get(was) === schluessel) return false; gemalt.set(was, schluessel); return true; };
  function zeige() {
    const f = o.farben();
    for (const zeigt of dabeiZeigen) zeigt();
    for (const t of rTasten) {
      if (!t.r.spur) continue;
      const an = t.r === o.gewaehlt, m = masse(t.leinwand, zeige);
      // Die Fahrt wird nur neu gerechnet, wenn sich einer der Werte geändert hat, die sie zuletzt gelesen hat.
      if (!neu(t, [an, f.farbe, f.licht, m.b, m.h].join()) && [...t.werte].every(([id, wert]) => o.wertVon(t.r, id) === wert)) continue;
      const werte = t.werte = new Map();
      const punkte = rollenBild(t.r.klangart, (id) => { if (!werte.has(id)) werte.set(id, o.wertVon(t.r, id)); return werte.get(id); });
      const st = stift(t.leinwand);
      if (!st) continue;
      const { g, b, h } = st, n = punkte.length - 1, farbe = (a) => (an ? rgba(f.farbe, a) : rgba(f.licht, a === 1 ? 0.42 : a * 0.33));
      kurve(g, n, (q) => q * b, (q) => 1 + (1 - punkte[Math.round(q * n)].pegel) * (h - 2), farbe, 0, h, 0.3);
      const letzte = punkte.findLastIndex((p) => p.linie !== null);
      kurve(g, letzte, (q) => q * letzte / n * b, (q) => 2 + (1 - punkte[Math.round(q * letzte)].linie) * (h - 4), farbe, 1.25);
    }
    const stufe = o.stufe();
    for (const t of dTasten) {
      t.knopf.setAttribute('aria-pressed', String(t.stufe === stufe));
      const grund = o.dauerGesperrt(t.stufe);
      if (t.knopf.disabled !== Boolean(grund)) { t.knopf.disabled = Boolean(grund); t.knopf.title = grund ?? `${taktName(t.takte)} ${t.takte <= 1 ? 'Takt' : 'Takte'}`; }
    }
    maleStrecke(f);
  }
  return { zeige, verlauf: () => null, fokus: (rolle) => rTasten.find((t) => t.r.rolle === rolle)?.knopf.focus({ preventScroll: true }) };
}

/**
 * Die Front von Styx.
 * @param {HTMLElement} huelle Inhalt des Fensters
 * @param {{ geraet: object, artInfo: object, katalog: object, schreibweg: object, sende: Function, ort?: object,
 *           zustand: { rolle?: string|null }, merke: (teil: object) => void }} ctx
 */
export function frontStyx(huelle, ctx) {
  const { artInfo, katalog, schreibweg, ort, sende = () => {} } = ctx;
  const projekt = () => schreibweg?.projekt?.();
  const geraetJetzt = () => projekt()?.extensions?.beatgeraete?.liste?.find((g) => g.id === ctx.geraet.id) ?? ctx.geraet;
  // Die Notenart steht im Katalog unter `spur.noteMode`; `spur` wird danach die Kennung der Projektspur (wie bei den Trommeln).
  const rollen = (artInfo.rollen ?? []).map((r) => ({ ...r, modus: r.spur?.noteMode ?? 'gate', spur: rolleZuSpur(geraetJetzt())[r.rolle] ?? null }));
  let gewaehlt = rollen.find((r) => r.rolle === ctx.zustand?.rolle && r.spur) ?? rollen.find((r) => r.spur) ?? rollen[0];
  const tafel = (klangart) => katalog?.klangarten?.find((k) => k.name === klangart)?.parameter ?? [];
  const bpm = () => bpmVon(projekt());
  const taktS = () => 240 / bpm();
  const muster = () => musterJetzt(ort, projekt());
  const dabei = new Set(UEBERGANG_VORGABE);

  huelle.classList?.add('gi-huelle');
  const wurzel = document.createElement('div');
  wurzel.className = 'gf gf-styx';
  huelle.append(wurzel);
  const platz = document.createElement('div');
  platz.className = 'gf-eigene-regler';
  platz.setAttribute('role', 'group');
  platz.setAttribute('aria-label', 'Klang');
  wurzel.append(platz);
  const melde = meldezeile(wurzel);

  /** Der Wert eines Reglers einer Rolle: live vor gespeichert, sonst die Vorgabe der Tafel. */
  function roh(r, id) {
    const w = r.spur ? (liveWert(r.spur, id) ?? spurWert(projekt(), r.spur, id)) : undefined;
    return Number.isFinite(w) ? w : (tafel(r.klangart).find((p) => p.id === id)?.vorgabe ?? 0);
  }
  /** Dasselbe, wie es klingt: Steht die Dauer in Takten, gilt das Tempo. */
  const wertVon = (r, id) => {
    const n = id === 'styx.timeSeconds' && STYX_PLAN[r.klangart]?.takt ? Math.round(roh(r, 'styx.timeBars')) : 0;
    return n ? DAUER_STUFEN[n] * taktS() : roh(r, id);
  };
  const dauerParam = (r) => tafel(r.klangart).find((p) => p.id === 'styx.timeSeconds');

  /** Werte einer oder mehrerer Rollen im bearbeiteten Muster: sofort zu hören, wenn es klingt, dann eine Tat. */
  function schreibeWerte(werte) {
    if (schreibweg?.liveErlaubt?.() ?? true) for (const [rolle, w] of Object.entries(werte)) {
      const spur = rollen.find((r) => r.rolle === rolle)?.spur;
      const stimme = spur ? stimmeVonSpur(projekt(), spur) : null;
      if (stimme) for (const [param, wert] of Object.entries(w)) sende({ type: 'seqGeraetParam', id: neueId(), stimme: stimmwahl(stimme), param, wert });
    }
    const rumpf = { tat: 'geraetWerte', geraet: ctx.geraet.id, werte };
    const id = schreibweg?.musterId?.() ?? null;
    if (id) rumpf.muster = id;
    schreibweg?.tat?.(rumpf, werteLokal(geraetJetzt(), rumpf));
    instrument?.aktualisiere();
  }
  /** Die Regler einer Dauer: in Takten, wo die Klangart das kann, sonst in Sekunden. */
  const dauerAls = (r, sekunden) => (STYX_PLAN[r.klangart].takt ? dauerWerte(sekunden, bpm()) : { 'styx.timeSeconds': sekunden });
  const stufe = (r) => {
    const takte = wertVon(r, 'styx.timeSeconds') / taktS();
    return DAUER_STUFEN.findIndex((n) => n && Math.abs(takte / n - 1) <= 0.01);
  };
  function setzeDauer(n) {
    const imTakt = Boolean(STYX_PLAN[gewaehlt.klangart].takt), sekunden = sekundenFuer(DAUER_STUFEN[n], bpm());
    // Ein zweiter Griff auf die gewählte Länge löst sie vom Tempo; der Klang bleibt.
    if (imTakt && Math.round(roh(gewaehlt, 'styx.timeBars')) === n) schreibeWerte({ [gewaehlt.rolle]: { 'styx.timeBars': 0, 'styx.timeSeconds': sekunden } });
    else schreibeWerte({ [gewaehlt.rolle]: imTakt ? { 'styx.timeBars': n, 'styx.timeSeconds': Math.min(sekunden, dauerParam(gewaehlt)?.max ?? sekunden) } : { 'styx.timeSeconds': sekunden } });
    spiele();
  }
  const dauerGesperrt = (n, r) => {
    const p = dauerParam(r), s = sekundenFuer(DAUER_STUFEN[n], bpm());
    if (STYX_PLAN[r.klangart].takt || !p || (s >= p.min && s <= p.max)) return null;
    return `${taktName(DAUER_STUFEN[n])} Takte sind ${Math.round(s)} s, hier gehen höchstens ${p.max} s`;
  };

  /** Im Stand: die Fahrt der gewählten Rolle, höchstens vier Sekunden gehalten. */
  function spiele() {
    if (ort?.aktuell?.()?.laeuft || !gewaehlt.spur) return;
    const lang = wertVon(gewaehlt, 'styx.timeSeconds'), halten = gewaehlt.modus === 'gate' ? klemme(lang, 0.18, 4) : 0.18, note = ANSPIELNOTE[gewaehlt.rolle] ?? 60;
    anspielen(sende, projekt(), gewaehlt.spur, note, 127, 1000 * halten);
    // Über Bluetooth hört man den Anschlag erst nach der Ausgabelatenz, und auch der gemessene Klang kommt so spät: Der Kopf wartet mit.
    instrument?.fahrtAb(gewaehlt.klangart === 'fximpact' ? 1.15 * lang : halten + 0.8 * roh(gewaehlt, 'amp.tailSeconds'), note, -hoerVersatz() / 1000);
  }

  // ── Die Noten von Styx im bearbeiteten Muster ────────────────────────────────────
  let notenStand = { projekt: null, muster: null, liste: [], stand: 0 };
  function noten() {
    const p = projekt(), id = muster().id;
    if (p !== notenStand.projekt || id !== notenStand.muster) {
      const zeileVon = new Map(rollen.map((r, i) => [r.spur, i]));
      const liste = (id ? schreibweg?.noten?.(id) ?? [] : []).filter((n) => n.trackId && zeileVon.has(n.trackId)).map((n) => {
        const i = zeileVon.get(n.trackId), von = tickVon(n.start);
        return { id: n.id, zeile: i, rolle: rollen[i].rolle, note: n.pitch, tick: von, bisTick: von + tickVon(n.duration), von: von / TAKT_TICKS, bis: (von + tickVon(n.duration)) / TAKT_TICKS };
      });
      notenStand = { projekt: p, muster: id, liste, stand: notenStand.stand + 1 };
    }
    return notenStand;
  }
  const kopf = () => { const o = ort?.aktuell?.(); return o?.laeuft ? (o.klingtTick ?? o.tick) / TAKT_TICKS : null; };

  function uebergang(von, bis) {
    const m = muster();
    if (!m.id) { melde('Kein Muster gewählt'); return; }
    const u = setzeUebergang({ noten: schreibweg?.noten?.(m.id) ?? [], laengeTicks: m.laengeTicks, spuren: Object.fromEntries(rollen.map((r) => [r.rolle, r.spur])),
      rollen: [...dabei], zielTakt: bis, takte: bis - von, bpm: bpm(), kennung: () => schreibweg?.neueKennung?.() ?? `geraet-note:${neueId()}` });
    if (u.gesperrt) { melde(u.gesperrt); return; }
    // Erst die Dauer, dann die Noten: Die Regler wirken am Anschlag.
    const werte = Object.fromEntries(Object.entries(u.werte).map(([rolle, w]) => [rolle, dauerAls(rollen.find((r) => r.rolle === rolle), w['styx.timeSeconds'])]));
    if (Object.keys(werte).length) schreibeWerte(werte);
    schreibweg?.aendereNoten?.({ ziel: { muster: m.id }, weg: u.weg, setzen: u.setzen });
    melde(u.hinweis);
  }
  function kehreUm() {
    const u = umkehren(tafel(gewaehlt.klangart), (id) => roh(gewaehlt, id));
    if (u.gesperrt) { melde(u.gesperrt); return; }
    schreibeWerte({ [gewaehlt.rolle]: u.werte });
    spiele();
  }

  // ── Das Instrument der gewählten Rolle ───────────────────────────────────────────
  let instrument = null, feld = null, klingt = { id: null, seit: 0 };
  const speicher = rollenSpeicher({ baue: baueRolle, weg: (w) => w.instrument.zerstoere() });
  /** Das Instrument einer Rolle mit seinem Übergangsfeld, auch einer, die gerade keiner sieht. */
  function baueRolle(r) {
    const w = { instrument: null, feld: null };
    w.instrument = baueInstrument(platz, ctx, {
      ...STYX_PLAN[r.klangart],
      feld: (anzeige, o) => (w.feld = baueUebergangsfeld(anzeige, { ...o, rollen, gewaehlt: r, dabei, wertVon, waehle, stufe: () => stufe(r), setzeDauer, dauerGesperrt: (n) => dauerGesperrt(n, r), kehreUm, kopf, noten, setze: uebergang,
        takte: () => Math.max(1, Math.ceil(muster().takte || 1)), fahrtTakte: () => klemme(Math.round(wertVon(r, 'styx.timeSeconds') / taktS()), 1, 8) })),
    }, { geraetJetzt, spurId: () => r.spur, rolle: r, melde, name: r.anzeigename, takt: () => ({ bpm: bpm() }) });
    return w;
  }
  function baue() {
    const w = speicher.zeige(gewaehlt?.spur ? gewaehlt : null);
    instrument = w?.instrument ?? null;
    feld = w?.feld ?? null;
    klingt = { id: null, seit: 0 };
  }
  function waehle(r, hoeren = false) {
    if (!r?.spur) return;
    if (r !== gewaehlt) {
      const fokus = platz.contains(document.activeElement);
      gewaehlt = r;
      ctx.merke?.({ rolle: r.rolle });
      baue();
      if (fokus) feld?.fokus(r.rolle);
    }
    if (hoeren) spiele();
  }
  baue();
  const abSchreibweg = schreibweg?.abonniere?.(() => { instrument?.aktualisiere(); });

  return {
    waehleRolle(rolle) { const r = rollen.find((x) => x.rolle === rolle); if (r && r !== gewaehlt) waehle(r); },
    /** Vorarbeit in der Ruhe: die Instrumente der Rollen daneben. */
    nachbarn: () => speicher.nachbarn(rollen.filter((r) => r.spur)),
    /** Im Lauf: Beginnt eine Note der Rolle, läuft der Kopf durch die Fahrt; die Strecke zeigt, wo das Muster steht. */
    laufpunkt() {
      feld?.zeige();
      const o = ort?.aktuell?.();
      if (!o?.laeuft || !instrument) { klingt = { id: null, seit: 0 }; return; }
      const tick = o.klingtTick ?? o.tick, jeTick = taktS() / TAKT_TICKS, lang = instrument.dauer();
      const fahne = gewaehlt.klangart === 'fximpact' ? 0.15 * lang : 0.8 * roh(gewaehlt, 'amp.tailSeconds');
      const n = noten().liste.find((x) => x.rolle === gewaehlt.rolle && x.tick <= tick && (tick - x.tick) * jeTick < (gewaehlt.modus === 'gate' ? (x.bisTick - x.tick) * jeTick : lang) + fahne);
      if (!n) { klingt = { id: null, seit: 0 }; return; }
      const seit = (tick - n.tick) * jeTick;
      if (n.id !== klingt.id || seit < klingt.seit) instrument.fahrtAb((gewaehlt.modus === 'gate' ? (n.bisTick - n.tick) * jeTick : lang) + fahne, n.note, seit);
      klingt = { id: n.id, seit };
    },
    menueOffen: () => false,
    presetWerte: () => geraetWerteAus(projekt(), geraetJetzt(), katalog),
    werte() { instrument?.aktualisiere(); },
    zerstoere() {
      abSchreibweg?.();
      speicher.leere();
      wurzel.remove();
    },
  };
}
