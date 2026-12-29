// Die Bilder der Klangliste: ein Klang als eine Note, gerechnet aus seinen Werten.
//
//   Ton          die Schwingung hinter dem Filter, darunter leise die Hüllkurve der Lautstärke
//   Schlag       der Schlag aus dem Modell der Engine (`trommel-modell.js`); ein Satz zeigt mehrere nebeneinander
//   Aufnahme     der gemessene Verlauf der Klangbank unter der eingestellten Hülle; der große Satz zeigt seine drei Stimmen übereinander
//   Übergang     die Filterfahrt hinauf, der Einschlag auf der Eins, die Fahrt hinunter
//   Schnipsel    keine Welle, sondern was das Preset mit der eigenen Aufnahme tut (`kokytos-schema.js`)
import { VOKALE } from './chor-bilder.js';
import { gewaehlteTaste, spielartTasten } from './geraet-front-klangbank.js';
import { abfall, ANFANG, eck, einfacherSchlag, einfacherTon, GRUND_HZ, rechneTon, saege, sinus } from './einfach-modell.js';
import { charonDrive, charonEcke, charonWelle, eckeBei, fahrtBei, filterLauf, hzZuX, klemme, stimmen, tonfolgeOkt } from './geraet-klangbild.js';
import { SCHWELL_TAKTE, schwellWeg } from './geraet-bild-satz.js';
import { lfoWert } from './geraet-bild-wellentafel.js';
import { LFO_JE_TAKT } from './geraet-modulbild.js';
import { hellstreifen, wertVon } from './klang-liste.js';
import { BANK_BILDER, bankVerlauf } from './klangbank-bilder.js';
import { maleSchnipsel } from './kokytos-schema.js';
import { legeWort } from './leinwand-wort.js';
import { phlegethonKlang } from './phlegethon-ton.js';
import { saitenklang } from './saiten-modell.js';
import { artVon, schlagModell, wellenzug } from './trommel-modell.js';
import { phasenklang } from './empusa-modell.js';

const TON_S = 1.6, SCHLAG_S = 0.9, AUFNAHME_S = 1.2;
/** Ein Takt der Kacheln: 128 BPM, wie das Gerät ihn im Stand annimmt. */
const TAKT_S = 1.875;
/** Sekunden an der Stelle `x` (0..1). */
const zeitBei = (x, ganz) => ganz * x * x;
/** Rückfall mit der Zeitkonstante `tau`: so meinen es Lethe, Charon und Makaria. Nach dieser Zeit fehlen erst 8,7 dB, `abfall` meint 60. */
const fall = (t, tau) => Math.exp(-Math.max(0, t) / Math.max(0.001, tau));
/** Wie eine Hülle steigt, über den Teil `u` (0..1) ihres Anstiegs. */
const STEIGT = Object.freeze({ rund: (u) => Math.sin(Math.PI / 2 * u), geladen: (u) => 1.2 * (1 - 6 ** -u), gerade: (u) => u, alsS: (u) => u * u * (3 - 2 * u) });

/** Hüllkurve einer Taste, die `halt` Sekunden liegt; `steigt` und `faellt`: ihre Form. */
const HALT_S = 1;
function adsr({ a = 0.002, d = 0.2, s = 0, r = 0.08, halt = HALT_S, steigt = STEIGT.rund, faellt = abfall }) {
  const auf = (t) => (t < a ? steigt(t / a) : s + (1 - s) * faellt(t - a, d));
  const oben = auf(halt);
  return (t) => (t < halt ? auf(t) : oben * faellt(t - halt, r));
}
/** Wie lange die Taste im Bild liegt: so lange, dass ein langsamer Anstieg oben ankommt. */
const haltZu = (a) => (a > 0.12 ? Math.min(1.45, a + 0.6) : HALT_S);

// ── Schwingung ───────────────────────────────────────────────────────────────────────────────────────────────────
/** Der gespielte Ton der Kacheln: A2, `GRUND_HZ`. */
const GRUND_NOTE = 45;

/** Lethe: Säge, Rechteck, zweite Säge, Sub; Filter mit eigener oder gekoppelter Hüllkurve. Als Tor bleibt der Ton laut, solange er liegt. */
function lethe(w) {
  const lese = (n) => w(`lethe.${n}`);
  const halt = haltZu(lese('attackSeconds')), art = { halt, steigt: STEIGT.geladen, faellt: fall };
  const stufen = adsr({ ...art, a: lese('attackSeconds'), d: lese('decaySeconds'), s: lese('sustain'), r: lese('releaseSeconds') });
  const huelle = Math.round(lese('vcaMode')) === 1 ? adsr({ ...art, a: 0.004, s: 1, r: 0.00125 }) : stufen;
  const oeffnet = Math.round(lese('filterEnvMode')) !== 1 ? stufen
    : adsr({ ...art, a: lese('filterAttackSeconds'), d: lese('filterDecaySeconds'), s: lese('filterSustain'), r: lese('filterReleaseSeconds') });
  const [a, b, c, d, r] = ['sawLevel', 'pulseLevel', 'osc2Level', 'subLevel', 'noiseLevel'].map(lese);
  const zwei = 2 ** (lese('osc2Semitones') / 12), breit = klemme(lese('pulseWidth'), 0.05, 0.95);
  const unten = [(p) => eck(p / 2), (p) => eck(p / 4), (p) => eck(p / 4, 0.25) + 0.5, (p) => sinus(p / 2), sinus][Math.round(lese('subMode'))] ?? ((p) => eck(p / 2));
  let saat = 1;
  const rauschen = () => { saat = (saat * 16807) % 2147483647; return saat / 1073741823.5 - 1; };
  const halbton = lese('tuneSemitones'), okt = tonfolgeOkt('lethe', w, GRUND_NOTE + halbton);
  return { huelle, oeffnet, halbton, filter: (fs) => filterLauf('lethe', w, fs, GRUND_HZ), ecke: (t) => eckeBei('lethe', w, oeffnet(t), okt),
    quelle: (p) => a * saege(p) + b * (eck(p, breit) - 2 * breit + 1) + c * saege(p * zwei + 0.31) + d * unten(p) + r * rauschen() };
}
/** Charon: Säge oder Rechteck, das Filter schnappt auf und fällt mit seinem Abfall zurück; ein Schritt ohne Akzent. */
function charon(w) {
  const lang = w('acid.ampDecaySeconds'), halbton = w('acid.tuneSemitones'), okt = tonfolgeOkt('acid', w, GRUND_NOTE + halbton);
  return { huelle: adsr({ a: Math.max(0.002, w('acid.attackSeconds') || 0), d: lang >= 30 ? Infinity : lang, r: 0.012, steigt: STEIGT.gerade, faellt: fall }),
    oeffnet: (t) => fall(t, w('acid.decaySeconds')), halbton, quelle: charonWelle(w), nach: charonDrive(w),
    filter: (fs) => filterLauf('acid', w, fs, GRUND_HZ), ecke: (t) => charonEcke(w, t, false, okt) };
}
/** Makaria: die sieben verstimmten Sägen mit den Pegeln und Abständen der Engine. */
function elysion(w) {
  const lese = (n) => w(`elysion.${n}`);
  const halt = haltZu(lese('attackSeconds')), art = { halt, steigt: STEIGT.geladen, faellt: fall }, halbton = lese('transposeSemitones');
  const saegen = stimmen(w).map((s, i) => ({ schritt: 2 ** (Math.sign(s.x) * s.x * s.x * 180 / 1200), pegel: s.h, ab: ANFANG[i] }));
  const oeffnet = adsr({ ...art, a: lese('filterAttackSeconds'), d: lese('filterDecaySeconds'), s: lese('filterSustain'), r: lese('releaseSeconds') });
  const okt = tonfolgeOkt('elysion', w, GRUND_NOTE + halbton);
  return { huelle: adsr({ ...art, a: lese('attackSeconds'), d: lese('decaySeconds'), s: lese('sustain'), r: lese('releaseSeconds') }), oeffnet, halbton,
    filter: (fs) => filterLauf('elysion', w, fs, GRUND_HZ), ecke: (t) => eckeBei('elysion', w, oeffnet(t), okt),
    quelle: (p) => { let y = 0; for (const s of saegen) y += s.pegel * saege(p * s.schritt + s.ab); return y; } };
}
/** Phlegethon: zwei Wellentafeln, Einklang, Unterton und zwei Filter; Bewegung und LFO ziehen die Form durch ihre Tafel. */
function phlegethon(w) {
  const lese = (n) => w(`phlegethon.${n}`), a = w('amp.attackSeconds'), art = { halt: haltZu(a), steigt: STEIGT.geladen, faellt: fall };
  const laut = adsr({ ...art, a, d: w('amp.decaySeconds'), s: w('amp.sustain'), r: w('amp.releaseSeconds') });
  const oeffnet = adsr({ ...art, a: lese('moveAttackSeconds'), d: lese('moveDecaySeconds'), s: lese('moveSustain'), r: lese('moveDecaySeconds') });
  const lfo = (n) => { const je = LFO_JE_TAKT[Math.round(lese(`${n}Sync`))] ?? 0, hz = je > 0 ? je / TAKT_S : lese(`${n}RateHz`), form = Math.round(lese(`${n}Wave`)); return (t) => lfoWert(form, t * hz); };
  const halbton = w('pitch.transposeSemitones') ?? 0, klang = phlegethonKlang(w, { bewegt: oeffnet, lfo1: lfo('lfo1'), lfo2: lfo('lfo2') });
  const okt = w('filter.keyTrack') * (GRUND_NOTE + halbton - 48) / 12, hub = w('filter.envOctaves'), tief = Math.abs(lese('lfo2Depth')) / 2;
  return { ...klang, oeffnet, halbton, huelle: (t) => laut(t) * (klang.ziel(3) ? 1 - tief + klang.auf(3, t) / 2 : 1),
    ecke: (t) => klemme(w('filter.baseHz') * 2 ** (okt + hub * oeffnet(t) + 4 * klang.auf(0, t)), 16, 21000) };
}
/** Tantalos: die gezupfte Saite, vorn vom Zug zusammengedrängt, danach im Takt der Feder heller und dunkler. */
const tantalos = (w) => saitenklang(w, { taktS: TAKT_S, haltS: HALT_S });
/** Empusa: vorn reißt der Biss die Schwingung auf, danach wird sie glatt; mit „Nachbiss“ immer wieder. */
const empusa = (w) => phasenklang(w, { taktS: TAKT_S, haltS: HALT_S });
/** Je Gerät seine Note in der Kachel: Hülle, Filterhülle, Quelle, Filter und Ecke. */
export const GERAETE = Object.freeze({ acidbass: charon, monosynth: lethe, supersaw: elysion, wavetable: phlegethon, stringbass: tantalos, phasesynth: empusa });

// ── Zeichnen ─────────────────────────────────────────────────────────────────────────────────────────────────────
/** Die Stille: eine Haarlinie, auf der jede Note steht. */
function ruhelinie(g, x0, b, h, farbe) {
  g.globalAlpha = 0.28;
  g.fillStyle = farbe;
  g.fillRect(x0, h / 2 - 0.5, b, 1);
  g.globalAlpha = 1;
}
/** Die Lautstärke als leise Fläche um die Mittellinie. */
function flaeche(g, x0, b, h, farbe, huelle) {
  const mitte = h / 2, hub = h / 2 - 2, n = huelle.length;
  g.beginPath();
  for (let i = 0; i < n; i += 1) g.lineTo(x0 + b * i / (n - 1), mitte - Math.max(0.5, huelle[i] * hub));
  for (let i = n - 1; i >= 0; i -= 1) g.lineTo(x0 + b * i / (n - 1), mitte + Math.max(0.5, huelle[i] * hub));
  g.closePath();
  g.globalAlpha = 0.17;
  g.fillStyle = farbe;
  g.fill();
  g.globalAlpha = 1;
}
/** Tal und Spitze je Spalte; Nachbarn berühren sich, sonst zerfiele eine steile Flanke in Striche. `luft`: so weit bleibt sie vom Rand weg. */
function saeulen(g, x0, b, h, farbe, bei, deckung = 0.95, luft = 2) {
  const mitte = h / 2, hub = h / 2 - luft;
  let ab = 0, auf = 0;
  ruhelinie(g, x0, b, h, farbe);
  g.fillStyle = farbe;
  g.globalAlpha = deckung;
  for (let x = 0; x < b; x += 1) {
    const [tal, spitze] = bei(x / b, (x + 1) / b);
    if (Math.max(Math.abs(tal), Math.abs(spitze), Math.abs(ab), Math.abs(auf)) > 0.012) {
      const oben = mitte - Math.max(spitze, ab) * hub, unten = mitte - Math.min(tal, auf) * hub, dick = Math.max(1.3, unten - oben);
      g.fillRect(x0 + x, (oben + unten - dick) / 2, 1, dick);
    }
    ab = tal;
    auf = spitze;
  }
  g.globalAlpha = 1;
}

function maleTon(g, b, h, farbe, k, gross) {
  const perioden = (gross ? 15 : 10) * 2 ** (klemme(k.halbton ?? 0, -14, 14) / 24);
  const { welle, huelle } = rechneTon(k, perioden, Math.round(b * 2.5), (x) => zeitBei(x, TON_S));
  ruhelinie(g, 0, b, h, farbe);
  flaeche(g, 0, b, h, farbe, huelle);
  g.beginPath();
  for (let i = 0, laut = false; i < welle.length && !(laut && huelle[i] < 0.004); i += 1) {
    laut ||= huelle[i] > 0.02;
    g.lineTo(b * i / (welle.length - 1), h / 2 - welle[i] * (h / 2 - 2.5));
  }
  g.strokeStyle = farbe;
  g.lineWidth = gross ? 1.5 : 1.2;
  g.lineJoin = 'round';
  g.stroke();
}

function maleSchlag(g, x0, b, h, farbe, m) {
  const n = 48;
  if (m.probe) {
    const { werte, dauer } = m.probe, zahl = werte.length / 2;
    const decke = (x) => klemme(m.decke(zeitBei(x, SCHLAG_S)), 0, 1);
    saeulen(g, x0, b, h, farbe, (von, bis) => {
      const i = Math.floor(zeitBei(von, SCHLAG_S) / dauer * zahl), j = Math.max(i + 1, Math.floor(zeitBei(bis, SCHLAG_S) / dauer * zahl));
      let tal = 0, spitze = 0;
      for (let c = i; c < j && c < zahl; c += 1) { tal = Math.min(tal, werte[2 * c]); spitze = Math.max(spitze, werte[2 * c + 1]); }
      return [tal * decke(von), spitze * decke(von)];
    }, 0.85);
    return;
  }
  const zahl = b > 120 ? 2400 : 1200, { y, huelle } = wellenzug(m, SCHLAG_S, zahl);
  flaeche(g, x0, b, h, farbe, Float32Array.from({ length: n }, (_, i) => huelle[Math.floor((zahl - 1) * (i / (n - 1)) ** 2)]));
  saeulen(g, x0, b, h, farbe, (von, bis) => {
    const i = Math.floor((zahl - 1) * von * von), j = Math.max(i + 1, Math.floor((zahl - 1) * bis * bis));
    let tal = 1, spitze = -1;
    for (let c = i; c < j; c += 1) { tal = Math.min(tal, y[c]); spitze = Math.max(spitze, y[c]); }
    return [tal, spitze];
  });
}

const RANG = ['kick', 'snare', 'clap', 'hat', 'tom', 'becken', 'grollen', 'rim', 'glocke'];
/** Welche Rollen eine kleine Kachel zeigt: je Schlagart eine, bei Handtrommeln gleichmäßig verteilt. */
export function schlagRollen(art, zahl) {
  const rollen = art.rollen.map((r) => r.rolle);
  if (rollen.length <= zahl) return rollen;
  if (art.front !== 'trommel' && art.front !== 'thanatos') return Array.from({ length: zahl }, (_, i) => rollen[Math.round(i * (rollen.length - 1) / (zahl - 1))]);
  const je = new Map();
  for (const r of rollen) if (!je.has(artVon(r))) je.set(artVon(r), r);
  const erste = RANG.filter((a) => je.has(a)).map((a) => je.get(a));
  return [...erste, ...rollen.filter((r) => !erste.includes(r))].slice(0, zahl);
}

function maleSatz(g, b, h, farbe, art, werteVon, gross) {
  const rollen = schlagRollen(art, gross ? 12 : 4), zeilen = gross && rollen.length > 6 ? 2 : 1, je = Math.ceil(rollen.length / zeilen);
  const luecke = gross ? 6 : 4, breit = (b - luecke * (je - 1)) / je, hoch = h / zeilen;
  rollen.forEach((r, i) => {
    g.save();
    g.translate(Math.round((i % je) * (breit + luecke)), Math.floor(i / je) * hoch);
    maleSchlag(g, 0, breit, hoch, farbe, schlagModell(r, werteVon(r)));
    g.restore();
  });
}

const CHOR_AUFNAHME = { u: 'oo', o: 'oh', a: 'ah', e: 'eh', i: 'ee' };
const gelesen = new Map();
function lies(wort) {
  if (!wort) return null;
  if (!gelesen.has(wort)) gelesen.set(wort, bankVerlauf(wort));
  return gelesen.get(wort);
}
/** Der Chor auf dem eingestellten Vokal. */
function chorBild(w) {
  const v = VOKALE.reduce((a, x) => (Math.abs(x.wert - w('sample.color')) < Math.abs(a.wert - w('sample.color')) ? x : a));
  return BANK_BILDER.chor[CHOR_AUFNAHME[v.kennung]].bild;
}
/** Der gemessene Verlauf der Aufnahme, die diese Werte spielen. */
const aufnahme = (art, w) => lies(art.front === 'threnos' ? chorBild(w) : gewaehlteTaste(spielartTasten(art.art), w)?.bild);
/** Die Hülle einer Klangbank: Sie steigt als S und fällt in ihren Zeiten auf ein Tausendstel. */
export const bankHuelle = (w, halt) => adsr({ a: w('amp.attackSeconds') ?? 0.01, d: w('amp.decaySeconds') ?? 1.5, s: w('amp.sustain') ?? 1, r: w('amp.releaseSeconds') ?? 0.5, halt, steigt: STEIGT.alsS });
/** Wie lange die Taste einer Klangbank im Bild liegt: so lange, dass ein langsamer Anstieg oben ankommt. */
const BANK_HALT_S = 0.75, bankHalt = (w) => ((w('amp.attackSeconds') ?? 0) > 0.3 ? w('amp.attackSeconds') + 0.6 : BANK_HALT_S);
/** Ein gehaltener Ton liest hinter dem Ende seines Bildes ab hier (Anteil des Bildes) hin und her. */
const WEITER_AB = 0.4;
/**
 * Eine Aufnahme über die Breite, mit ihrer lautesten Stelle so hoch wie die Fläche. `laut(t)` ist ihre Hülle; was von selbst
 * verklungen ist, bleibt still. Liegt die Taste nicht länger als sonst (`halt`), läuft sie auf der gedehnten Zeitachse der Töne und
 * Schläge: So bleibt auch ein Zupfer von sechzig Millisekunden zu sehen.
 */
function maleVerlauf(g, x0, b, h, farbe, verlauf, halt, laut, luft = 2) {
  const n = verlauf.length, ab = Math.round(WEITER_AB * n), hoehe = ([tal, spitze]) => Math.max(-tal, spitze), ganz = halt * AUFNAHME_S / BANK_HALT_S;
  const haelt = Math.max(...verlauf.slice(-12).map(hoehe)) > 0.1 * Math.max(...verlauf.map(hoehe)), zeit = (x) => (halt > BANK_HALT_S ? x * ganz : zeitBei(x, ganz));
  const spalte = (c) => { if (c < n || !haelt) return verlauf[c] ?? [0, 0]; const r = (c - n) % (2 * (n - ab)); return verlauf[r < n - ab ? n - 1 - r : ab + r - (n - ab)]; };
  const p = Array.from({ length: Math.ceil(b) }, (_, x) => {
    const von = zeit(x / b), i = von / AUFNAHME_S * n, j = zeit((x + 1) / b) / AUFNAHME_S * n, k = Math.floor(i), pegel = klemme(laut(von), 0, 1);
    if (j - i < 1.5) return [0, 1].map((s) => pegel * (spalte(k)[s] + (spalte(k + 1)[s] - spalte(k)[s]) * (i - k)));
    let tal = 0, spitze = 0;
    for (let c = k, schritt = Math.max(1, Math.floor((j - i) / 24)); c < j; c += schritt) { tal = Math.min(tal, spalte(c)[0]); spitze = Math.max(spitze, spalte(c)[1]); }
    return [pegel * tal, pegel * spitze];
  });
  const hoch = Math.max(0.01, ...p.map(hoehe));
  saeulen(g, x0, b, h, farbe, (von) => p[Math.round(von * b)].map((y) => y / hoch), 0.85, luft);
}
function maleAufnahme(g, b, h, farbe, art, w) {
  const verlauf = aufnahme(art, w), halt = bankHalt(w);
  if (!verlauf) return false;
  maleVerlauf(g, 0, b, h, farbe, verlauf, halt, bankHuelle(w, halt));
  return true;
}

/** Hekates Spielarten (gehalten, Tremolo, kurz, gezupft): was Streicher und Blech dann spielen, und ab welcher der Chor nur einen Stich singt. */
const SATZ_STREICHER = ['gehalten', 'tremolo', 'spiccato', 'pizzicato'], SATZ_BLECH = ['gehalten', 'gehalten', 'staccato', 'staccato'], SATZ_KURZ = 2;
/**
 * Hekate, der große Satz: ihre drei Stimmen übereinander wie in einer Partitur, oben der Chor, darunter Streicher und Blech. Jede ist
 * der gemessene Verlauf ihrer Aufnahme unter Hülle und Schwelle, ihre Zeile so hoch wie ihr Pegel; wer schweigt, fehlt.
 */
function maleTutti(g, b, h, farbe, w, gross) {
  const spielart = klemme(Math.round(w('hekate.articulation')), 0, 3), kurz = spielart >= SATZ_KURZ;
  const satz = [['Chor', w('hekate.choir'), chorBild(w)], ['Streicher', w('hekate.strings'), BANK_BILDER.streicher[SATZ_STREICHER[spielart]].bild], ['Blech', w('hekate.brass'), BANK_BILDER.posaunen[SATZ_BLECH[spielart]].bild]]
    .filter(([, pegel]) => pegel > 0.02);
  if (!satz.length) return false;
  // Eine Schwelle über Takte bekommt die Zeit, die sie braucht.
  const schwelle = kurz ? 0 : TAKT_S * (SCHWELL_TAKTE[Math.round(w('hekate.swellBars'))] ?? 0), halt = Math.max(schwelle, kurz ? BANK_HALT_S : bankHalt(w)), huelle = bankHuelle(w, halt);
  const weg = schwelle ? schwellWeg({ hub: w('hekate.swellDepth'), staerke: w('sample.dynamics') }).map((q) => 10 ** (q.db / 20)) : null;
  const summe = satz.reduce((a, [, pegel]) => a + pegel, 0), rand = gross ? 58 : 0, luecke = gross ? 6 : 1, hoch = h - luecke * (satz.length - 1) - (gross ? 4 : 0);
  let y = 0;
  for (const [name, pegel, bild] of satz) {
    const z = hoch * pegel / summe;
    g.save();
    g.translate(0, y);
    maleVerlauf(g, rand, b - rand, z, farbe, lies(bild), halt,
      (t) => huelle(t) * (t < schwelle ? weg[Math.floor(t / schwelle * (weg.length - 1))] : 1) * (kurz && name === 'Chor' ? abfall(t, 0.9) : 1), gross ? 2 : 0.5);
    g.restore();
    if (gross) legeWort(g, SCHRIFT, name, 8, Math.round(y + z / 2 + 3.5), '#9b978d', 'left', 'alphabetic');
    y += z + luecke;
  }
  return true;
}

/** Styx: der Weg auf die Eins und wieder herunter. Hoch steht für ein offenes Filter, die Fläche für die Lautstärke. */
function maleUebergang(g, b, h, farbe, art, werteVon, gross) {
  const rolle = (r) => (art.rollen.some((x) => x.rolle === r) ? { w: werteVon(r), klangart: art.rollen.find((x) => x.rolle === r).klangart } : null);
  const auf = rolle('riser'), ab = rolle('down'), schlag = rolle('impact');
  const vorher = auf ? auf.w('styx.timeSeconds') : 0, nachher = Math.max(1.5, Math.min(vorher || 4, (ab ?? schlag)?.w('styx.timeSeconds') ?? 2));
  const eins = b * vorher / (vorher + nachher), boden = h - 1, hub = h - 4, jeS = b / (vorher + nachher);
  const zug = (r, x0, lang) => {
    const n = Math.max(8, Math.round(lang * jeS / 2)), p = [];
    for (let i = 0; i <= n; i += 1) {
      const t = lang * i / n, s = fahrtBei(r.klangart, r.w, t), laut = klemme(1 + s.db / 48, 0, 1);
      p.push([x0 + t * jeS, boden - hub * klemme(hzZuX(s.hz), 0, 1), boden - hub * laut * 0.92]);
    }
    g.beginPath();
    g.moveTo(p[0][0], boden);
    for (const q of p) g.lineTo(q[0], q[2]);
    g.lineTo(p[n][0], boden);
    g.closePath();
    g.globalAlpha = 0.17;
    g.fill();
    g.globalAlpha = 1;
    g.beginPath();
    for (const q of p) g.lineTo(q[0], q[1]);
    g.stroke();
  };
  g.fillStyle = farbe;
  g.strokeStyle = farbe;
  g.lineWidth = gross ? 1.75 : 1.4;
  g.lineJoin = 'round';
  if (auf) zug(auf, 0, vorher);
  if (ab) zug(ab, eins, nachher);
  if (schlag) {
    // Der Einschlag: ein Strich auf der Eins, dahinter sein Körper, so lang wie er klingt.
    const lang = schlag.w('hit.decaySeconds') ?? 1;
    for (let x = 0; x < b - eins; x += 1) {
      const a = abfall(x / jeS, 1.6 * lang);
      if (a < 0.03) break;
      g.globalAlpha = 0.55 * a;
      g.fillRect(eins + x, boden - hub * a, 1, hub * a);
    }
    g.globalAlpha = 1;
    g.fillRect(eins - 0.75, 1, gross ? 2 : 1.5, boden - 1);
  }
}

const SCHRIFT = '11px "Bahnschrift", "Segoe UI Variable Text", "Segoe UI", sans-serif';
/** Der Streifen von dunkel bis hell am unteren Rand. Groß stehen die Wörter an seinen Enden, klein genügt die Stelle. */
function maleStreifen(g, b, h, e, farbe, gross) {
  const lage = hellstreifen(e);
  // Ohne eigene Töne gibt es nichts zu messen: Das große Bild sagt an dieser Stelle, wessen Klang es ist.
  if (!lage && gross && e.front === 'kokytos') legeWort(g, SCHRIFT, 'spielt deine Aufnahme', 8, h - 6, '#9b978d', 'left', 'alphabetic');
  if (!lage) return;
  const links = gross ? 46 : 5, rechts = gross ? 28 : 5, weit = b - links - rechts, y = h - (gross ? 11 : 5), hoch = gross ? 3 : 2;
  g.fillStyle = farbe;
  g.globalAlpha = 0.22;
  g.fillRect(links, y, weit, hoch);
  g.globalAlpha = 1;
  const breit = Math.max(gross ? 6 : 4, (lage[1] - lage[0]) * weit), mitte = links + weit * (lage[0] + lage[1]) / 2;
  g.fillRect(klemme(mitte - breit / 2, links, links + weit - breit), y, breit, hoch);
  if (!gross) return;
  legeWort(g, SCHRIFT, 'dunkel', 8, y + 5, '#9b978d', 'left', 'alphabetic');
  legeWort(g, SCHRIFT, 'hell', b - 8, y + 5, '#9b978d', 'right', 'alphabetic');
}

/**
 * Zeichnet einen Eintrag der Klangliste in `b` × `h` CSS-Pixel.
 * @param {CanvasRenderingContext2D} g
 * @param {object} e aus `klang-liste.js`
 * @param {object|null} katalog
 * @param {{ farbe: string, gross?: boolean, worte?: boolean }} o  `gross`: mehr Einzelheiten (zwölf Stimmen eines Satzes, längere Welle);
 * `worte`: mit Wörtern am Streifen
 * @returns {boolean} ob es ein Bild gibt. Ein Gerät ohne Zeichner bekommt vom Aufrufer sein Zeichen statt einer schwarzen Fläche.
 */
export function maleKlang(g, b, h, e, katalog, { farbe, gross = false, worte = gross }) {
  maleStreifen(g, b, h, e, farbe, worte);
  return maleBild(g, b, h - (worte ? 16 : 5), e, katalog, farbe, gross) !== false;
}
function maleBild(g, b, h, e, katalog, farbe, gross) {
  if (e.quelle === 'einfach') {
    const w = (id, sonst) => (Number.isFinite(e.werte?.[id]) ? e.werte[id] : sonst);
    if (['kick', 'snare', 'hihat', 'clap', 'tom', 'rim', 'cowbell', 'metalhat', 'noise'].includes(e.klang)) maleSchlag(g, 0, b, h, farbe, einfacherSchlag(e.klang, w));
    else maleTon(g, b, h, farbe, einfacherTon(e.klang, w), gross);
    return true;
  }
  const art = katalog?.geraetearten?.find((a) => a.art === e.art);
  if (!art) return false;
  const werteVon = (rolle) => (kennung) => wertVon(katalog, art, e.preset, rolle, kennung);
  if (art.familie === 'uebergang') maleUebergang(g, b, h, farbe, art, werteVon, gross);
  else if (art.familie === 'trommeln') maleSatz(g, b, h, farbe, art, werteVon, gross);
  else {
    const w = werteVon(art.rollen[0].rolle);
    if (GERAETE[art.art]) maleTon(g, b, h, farbe, GERAETE[art.art](w), gross);
    else if (art.front === 'hekate') return maleTutti(g, b, h, farbe, w, gross);
    else if (art.front === 'kokytos') maleSchnipsel(g, b, h, farbe, w, gross);
    else return maleAufnahme(g, b, h, farbe, art, w);
  }
  return true;
}
