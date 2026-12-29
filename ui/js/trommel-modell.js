// Der Trommelschlag als Rechnung: aus den Reglerwerten einer Stimme dieselben Hüllkurven, Tonfahrten und Filter, mit
// denen die Engine sie klingen lässt (`engine/src/audio/sequenzer/geraete/thanatos.rs`, `trommeln.rs`,
// `metallbank.rs`). Die Bilder (`geraet-bild-trommel.js`) zeichnen nur, was hier steht: keine Zierkurve.

import { kennlinie } from './geraet-anzeige.js';
import { schlagWelle } from './schlagwerk-bilder.js';
import { streuwert } from './streuung.js';
import { BOGEN, HOEHE, ZEICHNEN, ZEIT, tonkurve } from './tonkurve.js';

/** Die Art einer Rolle. */
export function artVon(rolle) {
  const r = String(rolle ?? '').toLowerCase();
  if (/rumble/.test(r)) return 'grollen';
  if (/kick/.test(r)) return 'kick';
  if (/snare/.test(r)) return 'snare';
  if (/clap/.test(r)) return 'clap';
  if (/tom/.test(r)) return 'tom';
  if (/rim/.test(r)) return 'rim';
  if (/bell/.test(r)) return 'glocke';
  if (/hat/.test(r)) return 'hat';
  if (/crash|ride|cymbal/.test(r)) return 'becken';
  return 'kick';
}

const klemme = (x, a, b) => Math.min(b, Math.max(a, x));
const halbton = (ht) => 2 ** (ht / 12);
const zuHalbton = (faktor) => 12 * Math.log2(faktor);
/** Abklingen auf ein Tausendstel in `t60` Sekunden. */
const abkling = (t, t60) => (t < 0 ? 0 : 10 ** (-3 * t / t60));

// Betrag der drei Filterformen zweiter Ordnung und des Einpol-Tiefpasses bei der Frequenz f.
const tp = (f, fc, q) => { const w = f / fc; return 1 / Math.hypot(1 - w * w, w / q); };
const hp = (f, fc, q) => { const w = f / fc; return w * w * tp(f, fc, q); };
const bp = (f, fc, q) => { const w = f / fc; return w / q * tp(f, fc, q); };
const tp1 = (f, fc) => 1 / Math.hypot(1, f / fc);

// Sechs Rechtecke der Metallbank (`metallbank.rs`, Frequenzen): Kerberos und Hypnos.
const METALL = [[205.3, 369.6, 304.4, 522.7, 800, 540], [245, 306, 365, 415, 437, 619]];
// Einzeltöne der Blechtafeln (`thanatos.rs`, Rezepte): Hz und Pegel.
const BLECH = {
  offen: [[3940, 0.16], [5390, 0.22], [7310, 0.28], [8870, 0.30], [10570, 0.22], [12880, 0.14]],
  crash: [[523, 0.16], [787, 0.15], [1130, 0.15], [1570, 0.13], [2240, 0.13], [3170, 0.11]],
  ride: [[1284, 0.16], [2153, 0.24], [3271, 0.42], [4418, 0.38], [5683, 0.46], [7049, 0.32], [8611, 0.26], [10390, 0.18]],
};

/** Der Grundton des Kicks, wortgleich zu `kick_grundton` in `thanatos.rs`: Folgt er der Note, bestimmt „Ton“ nur noch die Oktave. */
export function kickGrundton(note, tonHz, folgt) {
  if (!(folgt >= 0.5)) return tonHz;
  const f = 440 * 2 ** ((note - 69) / 12), lage = Math.max(tonHz, 10) / Math.SQRT2;
  return f * 2 ** -Math.floor(Math.log2(f / lage));
}

/** Der Ton, den das Grollen von der Kick übernimmt, in den Grenzen seines Reglers; `null`: keine Kick, oder beide stehen schon
 * gleich (näher als eine Stelle der Anzeige). `kick`: Grundfrequenz der Kick, `jetzt`: der Ton des Grollens. */
export function grollenWieKick(kick, jetzt, { min = 20, max = 200 } = {}) {
  if (!Number.isFinite(kick)) return null;
  const hz = Math.min(max, Math.max(min, kick));
  return Math.abs(hz - jetzt) < 0.05 ? null : hz;
}

/**
 * Das Modell eines Schlags.
 * - `toene`: Teiltöne `{ hz: (t) => Hz, h: (t) => Ausschlag, form }`, `rausch(t)`: Ausschlag des Rauschens, `druck` (dB) mit
 *   seiner Kennlinie `druckArt`
 * - `zeit`: der Griff am Ende `{ id, t: Sekunden bis −20 dB, wertVon(t) }`; `anschlag`: der Griff am Anfang
 *   `{ id, umgekehrt }` (senkrecht 0 bis Höchstwert); `weitere`: zusätzliche Zeitgriffe `{ kennung, id, t, hoch, wertVon(t) }`
 * - `decke(t)` und `probe` (`{ werte, dauer }`): nur bei echten Aufnahmen: die Hülle, unter der sie klingt, und ihr Wellenbild
 * - `ton`: Tonfahrt `{ hz(t), grund, dauer, griffe }`, von Hand gezeichnet auch `zeichnung` (`tonkurve`); `klang`: `{ von, bis, kurve(f), zweite?(f), linien, griffe }`, `zweite` ist
 *   der Anteil, der nur beim Anschlag klingt
 * - `stoss`: das Rauschen am Anfang `{ menge, hz, t60, art, impuls }`; `pumpen` (Grollen) und `raum` (Clap): ihre Werte
 * @param {string} rolle
 * @param {(id: string) => number | undefined} wert liest einen Reglerwert; undefined, wenn die Stimme ihn nicht hat
 * @param {{ note?: number }} [spiel] die gespielte MIDI-Note; nur der Kick mit „Ton folgt Note“ richtet sich danach
 */
export function schlagModell(rolle, wert, { note = 36 } = {}) {
  const art = artVon(rolle);
  const w = (id, sonst) => { const x = wert(id); return Number.isFinite(x) ? x : sonst; };
  const hat = (id) => Number.isFinite(wert(id));
  const m = { art, toene: [], rausch: null, decke: null, druck: 0, druckArt: 'soft', zeit: null, weitere: [], anschlag: null, ton: null, klang: null, stoss: null,
    pumpen: null, raum: null };
  const ende = (id, faktor, ab = 0) => {
    m.zeit = { id, t: ab + w(id, 1) * faktor / 3, wertVon: (t) => Math.max(0, t - ab) * 3 / faktor };
  };

  if (hat('sample.hit')) {
    // Eine echte Aufnahme (`probenspiel.rs`): ihr Wellenbild unter der eingestellten Hülle, rechts das Filter.
    const an = w('amp.attackSeconds', 0.002);
    const ab = w('amp.decaySeconds', 12);
    const rest = w('amp.sustain', 0);
    m.decke = (t) => (t < an ? (t / an) ** 2 * (3 - 2 * t / an) : rest + (1 - rest) * abkling(t - an, ab));
    ende('amp.decaySeconds', 1, an);
    // Höher gestimmt läuft die Aufnahme schneller ab.
    const welle = schlagWelle(Math.round(w('sample.hit', 0)));
    if (welle) m.probe = { werte: welle.werte, dauer: welle.dauer / halbton(w('pitch.transposeSemitones', 0)) };
    const ecke = w('filter.baseHz', 14000);
    const unten = w('filter.lowCutHz', 20);
    const q = 1 / (0.7653669 * 0.18 ** w('filter.resonance', 0));
    const waerme = w('sample.warmth', 0);
    const biss = w('sample.bite', 0);
    // Zwei Glieder hintereinander, zusammen 24 dB je Oktave wie bei allen Klangbänken.
    const bei = (x, hz) => (1 + 0.9 * waerme / (1 + (x / 280) ** 2)) * (1 - 0.17 * waerme) * tp(x, hz, q) * tp(x, hz, 0.5412) * hp(x, unten, 0.707);
    // Der Biss öffnet das Filter am Anschlag um bis zu 1,2 Oktaven und hebt den Pegel um bis zur Hälfte.
    m.klang = { von: 40, bis: 20000, linien: [], kurve: (x) => bei(x, ecke), zweite: biss > 0.01 ? (x) => bei(x, ecke * 2 ** (1.2 * biss)) * (1 + 0.5 * biss) : null, griffe: [
      { name: 'Low-Cut', hz: unten, x: { id: 'filter.lowCutHz', wertVon: (x) => x } },
      { name: 'Öffnen', hz: ecke, x: { id: 'filter.baseHz', wertVon: (x) => x } },
    ] };
  } else if (hat('vcokick.tuneHz')) {
    const folgt = w('vcokick.followNote', 0) >= 0.5, grund = kickGrundton(note, w('vcokick.tuneHz', 49), folgt ? 1 : 0);
    const t1 = w('vcokick.sweepSemitones', 24);
    const t2 = Math.min(w('vcokick.snapSemitones', 12), 48 - t1);
    const f1 = w('vcokick.sweepMs', 18) / 1000;
    const f2 = w('vcokick.snapMs', 6) / 1000;
    const kurve = w('vcokick.sweepCurve', 0.5);
    const [a1, a2] = [halbton(t1) - 1, halbton(t1 + t2) - halbton(t1)];
    // Rest ε = 0,02: Beide Stufen erreichen nach ihrer Dauer genau den Grundton.
    const stufe = (t, dauer) => Math.max(0.02 ** (t / dauer) - 0.02, 0) / 0.98;
    const fahrt = (t) => {
      const s1 = stufe(t, f1); const s2 = stufe(t, f2);
      const lin = grund * (1 + a1 * s1 + a2 * s2);
      return lin + kurve * (grund * halbton(t1 * s1 + t2 * s2) - lin);
    };
    // Gezeichnet führen fünf Punkte statt der zwei Stufen. Anfang, Dauer und Grundton bleiben, wo sie sind.
    const zeichnung = w(ZEICHNEN, 0) >= 0.5 ? tonkurve({ start: t1 + t2, dauer: Math.max(f1, f2), kurve,
      zeit: ZEIT.map((id) => w(id, 0)), hoehe: HOEHE.map((id) => w(id, 0)), bogen: BOGEN.map((id) => w(id, 0)) }) : null;
    const hz = zeichnung ? (t) => grund * zeichnung.faktor(t) : fahrt;
    const halt = w('vcokick.holdMs', 25) / 1000;
    const t60 = w('drum.decayT60Seconds', 0.42);
    const form = 1 + 3 * w('vcokick.shape', 0.15);
    const attack = 0.9 * w('vcokick.attackAmount', 0.5);
    m.toene.push({ hz, h: (t) => (t < halt ? 1 : abkling(t - halt, t60)), form });
    m.rausch = (t) => attack * abkling(t, 0.012);
    m.druck = w('vcokick.driveDb', 6);
    m.druckArt = ['soft', 'hard', 'asym'][Math.round(w('vcokick.driveMode', 0))] ?? 'soft';
    ende('drum.decayT60Seconds', 1, halt);
    m.weitere.push({ kennung: 'halt', id: 'vcokick.holdMs', t: halt, hoch: 0.94, wertVon: (t) => t * 1000 });
    m.anschlag = { id: 'vcokick.attackAmount' };
    m.ton = { hz, grund, dauer: Math.max(f1, f2), fahrt, zeichnung, start: t1 + t2, schnalz: t2, kurve, folgt, griffe: [
      { name: 'Tiefe', t: 0, hz: grund * halbton(t1 + t2), y: { id: 'vcokick.sweepSemitones', wertVon: (f) => zuHalbton(f / grund) - t2 } },
      { name: 'Schnalz', t: f2, hz: hz(f2), x: { id: 'vcokick.snapMs', wertVon: (t) => t * 1000 } },
      // Folgt der Ton der Note, gibt es senkrecht nichts zu ziehen: Der Griff bliebe stehen und spränge dann um eine Oktave.
      { name: 'Ton', t: f1, hz: grund, x: { id: 'vcokick.sweepMs', wertVon: (t) => t * 1000 }, y: folgt ? null : { id: 'vcokick.tuneHz', wertVon: (f) => f } },
    ] };
    const attackTon = w('vcokick.attackHz', 3500);
    const farbe = w('vcokick.colorHz', 9000);
    const tief = w('vcokick.highpassHz', 30);
    const kurve2 = (x) => (farbe < 17500 ? tp1(x, farbe) ** 2 : 1) * hp(x, tief, 0.707);
    m.stoss = { menge: attack, hz: attackTon, t60: 0.012, art: 'band', impuls: 3 };
    m.klang = { von: 20, bis: 20000, kurve: kurve2, zweite: (x) => attack * bp(x, attackTon, 0.7) * kurve2(x),
      linien: obertoene(form, m.druck, m.druckArt).map((p, k) => ({ hz: grund * (k + 1), pegel: p * kurve2(grund * (k + 1)) })), griffe: [
        { name: 'Low-Cut', hz: tief, x: { id: 'vcokick.highpassHz', wertVon: (x) => x } },
        { name: 'Attackton', hz: attackTon, linie: attack * kurve2(attackTon), x: { id: 'vcokick.attackHz', wertVon: (x) => x } },
        { name: 'Farbe', hz: farbe, x: { id: 'vcokick.colorHz', wertVon: (x) => x } },
      ] };
  } else if (hat('kick.tuneHz')) {
    const grund = w('kick.tuneHz', 52);
    const t60 = w('drum.decayT60Seconds', 0.6);
    const anhebung = halbton(w('kick.attackSemitones', 15)) - 1;
    const seufzer = halbton(w('kick.sagSemitones', 1)) - 1;
    const schub = w('kick.secondPulse', 0.3);
    const verlauf = (t) => { if (t < 0.001) return 1; if (t >= 0.006) return 0; const x = (t - 0.001) / 0.005; return 1 - x * x * (3 - 2 * x); };
    const huelle = (t) => abkling(t, t60) * (t < 0.006 ? 1 / (1 + schub) : 1);
    const hz = (t) => grund * (1 + anhebung * verlauf(t) + seufzer * abkling(t, t60));
    const klick = w('kick.clickAmount', 0.5);
    m.toene.push({ hz, h: huelle, form: 1 });
    m.klick = (t) => (t < 0.001 ? klick : -klick * Math.exp(-(t - 0.001) / 0.00053) * 0.85);
    m.druck = 20 * Math.log10(1 + 2 * w('kick.drive', 0));
    ende('drum.decayT60Seconds', 1);
    m.anschlag = { id: 'kick.clickAmount' };
    m.ton = { hz, grund, dauer: 0.006, griffe: [
      { name: 'Tiefe', t: 0, hz: hz(0), y: { id: 'kick.attackSemitones', wertVon: (f) => zuHalbton(Math.max(1, f / grund - seufzer)) } },
      { name: 'Ton', t: 0.03, hz: hz(0.03), y: { id: 'kick.tuneHz', wertVon: (f) => f / (1 + seufzer * abkling(0.03, t60)) } },
    ] };
    const farbe = w('kick.colorHz', 4000);
    // Der Klick ist der 1-ms-Puls selbst, hinter einem Hochpass bei 300 Hz; die Farbe ist ein Tiefpass erster Ordnung.
    const puls = (x) => { const u = Math.PI * x * 0.001; return Math.abs(Math.sin(u) / u); };
    m.klang = { von: 20, bis: 20000, kurve: (x) => tp1(x, farbe), zweite: (x) => 1.6 * klick * puls(x) * (x / 300) / Math.hypot(1, x / 300) * tp1(x, farbe),
      linien: obertoene(1, m.druck).map((p, k) => ({ hz: grund * (k + 1), pegel: p * tp1(grund * (k + 1), farbe) })),
      griffe: [{ name: 'Farbe', hz: farbe, x: { id: 'kick.colorHz', wertVon: (x) => x } }] };
  } else if (art === 'tom') {
    const vco = hat('vcotom.tuneHz');
    const f = w(vco ? 'vcotom.tuneHz' : 'tom.tuneHz', 130);
    const d = w('drum.decayScale', 1);
    const t60 = vco ? 0.5 * d * (125 / f) ** 0.25 : 0.43 * d;
    const hub = vco ? halbton(w('vcotom.sweepSemitones', 7)) - 1 : 0.17;
    const tau = vco ? 0.028 : 0.023;
    const hz = (t) => f * (1 + hub * Math.exp(-t / tau));
    const attack = vco ? 0.55 * w('vcotom.attackAmount', 0.4) : 0.08;
    m.toene.push({ hz, h: (t) => 0.8 * abkling(t, t60), form: 1 },
      { hz: (t) => hz(t) * (vco ? 1.5 : 1.58), h: (t) => 0.2 * abkling(t, vco ? 0.35 * t60 : 0.16 * d), form: 1 });
    m.rausch = (t) => attack * abkling(t, vco ? 0.018 : 0.065 * d);
    m.druck = w('vcotom.driveDb', 0);
    ende('drum.decayScale', t60 / d);
    if (vco) m.anschlag = { id: 'vcotom.attackAmount' };
    m.ton = { hz, grund: f, dauer: 0.08, griffe: [
      ...(vco ? [{ name: 'Tonfahrt', t: 0, hz: hz(0), y: { id: 'vcotom.sweepSemitones', wertVon: (x) => zuHalbton(x / f) } }] : []),
      { name: 'Ton', t: 0.1, hz: hz(0.1), y: { id: vco ? 'vcotom.tuneHz' : 'tom.tuneHz', wertVon: (x) => x / (1 + hub * Math.exp(-0.1 / tau)) } },
    ] };
    if (vco) m.stoss = { menge: attack, hz: 3000, t60: 0.018, art: 'tief', impuls: 0 };
    const laut = obertoene(1, m.druck);
    m.klang = { von: 40, bis: 16000, linien: [...laut.map((p, k) => ({ hz: f * (k + 1), pegel: p })), { hz: f * (vco ? 1.5 : 1.58), pegel: 0.24 }],
      kurve: vco ? (x) => attack * tp(x, 3000, 0.707) : (x) => attack * bp(x, 1700, 1.2), griffe: [] };
  } else if (art === 'grollen') {
    const f = w('rumble.tuneHz', 49);
    const t60 = w('rumble.lengthT60Seconds', 1.6);
    const tiefe = w('rumble.duckAmount', 0.9);
    const rueck = w('rumble.returnSeconds', 0.22);
    const vor = w('rumble.offsetSeconds', 0);
    const pumpen = (t) => 1 - tiefe * Math.exp(-3 * t / rueck);
    m.toene.push({ hz: (t) => f * (1 + Math.exp(-t / 0.03)), h: (t) => (t < vor ? 0 : Math.min(1, (t - vor) / 0.03) * abkling(t - vor, t60) * pumpen(t)), form: 1 });
    m.druck = w('rumble.driveDb', 4);
    m.pumpen = { tiefe, rueck };
    ende('rumble.lengthT60Seconds', 1, vor);
    m.weitere.push({ kennung: 'versatz', id: 'rumble.offsetSeconds', t: vor, hoch: 0.08, wertVon: (t) => t });
    m.anschlag = { id: 'rumble.duckAmount', umgekehrt: true };
    const grenze = w('rumble.lowpassHz', 110);
    m.klang = { von: 20, bis: 1000, linien: obertoene(1, m.druck).map((p, k) => ({ hz: f * (k + 1), pegel: p * (k ? 0.7 : tp(f, grenze, 1)) })),
      kurve: (x) => tp(x, grenze, 1) * hp(x, 25, 0.707), griffe: [
      { name: 'Ton', hz: f, linie: tp(f, grenze, 1), x: { id: 'rumble.tuneHz', wertVon: (x) => x } },
      { name: 'Tiefpass', hz: grenze, x: { id: 'rumble.lowpassHz', wertVon: (x) => x } },
    ] };
  } else if (art === 'snare') {
    const vco = hat('vcosnare.tone');
    const s = halbton(w('drum.tuneSemitones', 0));
    const ton = w(vco ? 'vcosnare.tone' : 'snare.tone', 0.5);
    const teppich = w(vco ? 'vcosnare.snappy' : 'snare.snappy', 0.6);
    const kessel = w(vco ? 'vcosnare.bodyDecayScale' : 'snare.bodyDecayScale', 1);
    const nach = w(vco ? 'vcosnare.wireDecayScale' : 'snare.wireDecayScale', 1);
    const pegel = w('snare.bodyLevel', 1);
    const hoch = w('snare.bodyHighpassHz', 20);
    const beug = vco ? halbton(w('vcosnare.bendSemitones', 7)) - 1 : 0;
    const [f1, f2] = (vco ? [185, 335] : [182, 327]).map((x) => x * s);
    const [g1, g2] = vco ? [0.8, 0.3 + 0.3 * ton] : [pegel * (0.85 * (1 - ton) + 0.1 * teppich), pegel * (0.85 * ton + 0.1 * teppich)];
    const [z1, z2] = vco ? [0.17 * kessel, 0.095 * kessel] : [0.21 * kessel, 0.125 * kessel];
    const zr = vco ? 0.24 * nach : 0.15 * nach;
    const biege = (f) => (t) => f * (1 + beug * Math.exp(-t / 0.007));
    m.toene.push({ hz: biege(f1), h: (t) => 0.8 * g1 * abkling(t, z1), form: 1 }, { hz: biege(f2), h: (t) => 0.8 * g2 * abkling(t, z2), form: 1 });
    m.rausch = vco ? (t) => teppich * (0.6 * abkling(t, zr) + 0.5 * abkling(t, 0.075 * nach)) : (t) => 0.9 * teppich * abkling(t, zr);
    m.druck = w('vcosnare.driveDb', 0);
    ende(vco ? 'vcosnare.wireDecayScale' : 'snare.wireDecayScale', zr / nach);
    m.weitere.push({ kennung: 'fell', id: vco ? 'vcosnare.bodyDecayScale' : 'snare.bodyDecayScale', t: z1 / 3, hoch: 0.5 + 0.4 * Math.min(1, g1), wertVon: (t) => 3 * t / (z1 / kessel) });
    m.anschlag = { id: vco ? 'vcosnare.snappy' : 'snare.snappy' };
    const bezug = vco ? 185 : 182;
    m.ton = { hz: biege(f1), grund: f1, dauer: 0.02, griffe: [
      ...(vco ? [{ name: 'Beugung', t: 0, hz: f1 * (1 + beug), y: { id: 'vcosnare.bendSemitones', wertVon: (f) => zuHalbton(f / f1) } }] : []),
      { name: 'Stimmung', t: 0.03, hz: f1, y: { id: 'drum.tuneSemitones', wertVon: (f) => zuHalbton(f / bezug) } },
    ] };
    const ecke = 4000 * 3.25 ** ton;
    m.klang = { von: 60, bis: 16000, linien: [{ hz: f1, pegel: g1 }, { hz: f2, pegel: g2 }],
      kurve: vco ? (x) => teppich * (0.6 * hp(x, 1800, 0.7) + 0.4) * tp(x, ecke, 0.6) * hp(x, 110, 0.707)
        : (x) => teppich * hp(x, 1800, 0.7) * (x < 1000 && hoch > 20.5 ? hp(x, hoch, 0.7) : 1),
      griffe: [
        { name: 'Stimmung', hz: f1, linie: g1, x: { id: 'drum.tuneSemitones', wertVon: (x) => zuHalbton(x / (vco ? 185 : 182)) } },
        ...(vco ? [{ name: 'Ton', hz: ecke, x: { id: 'vcosnare.tone', wertVon: (x) => Math.log(x / 4000) / Math.log(3.25) } }] : []),
      ] };
  } else if (art === 'clap') {
    const raum = hat('roomclap.toneHz');
    const s = halbton(w('drum.tuneSemitones', 0));
    const breite = w(raum ? 'roomclap.spread' : 'clap.spread', 1);
    const fahne = w(raum ? 'roomclap.tailT60Seconds' : 'clap.tailT60Seconds', 0.3);
    const ein = raum ? [0, 1, 2, 3].map((k) => k * 0.0105 * breite / klemme(s, 0.5, 2)) : [0, 0.009, 0.020, 0.031].map((t) => t * breite);
    m.rausch = raum
      ? (t) => { // Sägezahn: Jeder Stoß beginnt neu, der vorige endet; dann Hauptstoß und Fahne.
        if (t >= ein[3]) return (abkling(t - ein[3], 0.085) + 0.32 * abkling(t - ein[3], fahne)) / 1.32;
        const k = t >= ein[2] ? 2 : t >= ein[1] ? 1 : 0;
        return (1 - 0.12 * k) * abkling(t - ein[k], 0.022) / 1.32;
      }
      : (t) => (ein.reduce((a, e, k) => a + [1, 0.75, 0.9, 0.7][k] * abkling(t - e, 0.024), 0) + (t >= ein[3] ? 0.3 * abkling(t - ein[3], fahne) : 0)) / 1.2;
    m.druck = w('roomclap.driveDb', 0);
    ende(raum ? 'roomclap.tailT60Seconds' : 'clap.tailT60Seconds', 1, ein[3]);
    m.weitere.push({ kennung: 'streuung', id: raum ? 'roomclap.spread' : 'clap.spread', t: ein[3], hoch: 0.94, wertVon: (t) => t * breite / ein[3] });
    if (raum) {
      const ton = w('roomclap.toneHz', 1150);
      const biss = w('roomclap.bite', 0.35);
      m.raum = { menge: w('roomclap.roomAmount', 0), t60: w('roomclap.roomT60Seconds', 1.2), vor: w('roomclap.roomPredelayMs', 18) / 1000, daempf: w('roomclap.roomDampHz', 6000), tief: w('roomclap.roomHighpassHz', 450) };
      m.anschlag = { id: 'roomclap.bite' };
      m.klang = { von: 150, bis: 16000, linien: [], kurve: (x) => (bp(x, ton * s, 1.6) + 0.5 * biss * hp(x, 2.45 * ton * s, 0.7)) * hp(x, 280, 0.707),
        zweite: biss > 0.01 ? (x) => 0.5 * biss * hp(x, 2.45 * ton * s, 0.7) : null,
        griffe: [{ name: 'Ton', hz: ton * s, x: { id: 'roomclap.toneHz', wertVon: (x) => x / s } }] };
    } else m.klang = { von: 150, bis: 16000, linien: [], kurve: (x) => bp(x, 1200, 0.9), griffe: [] };
  } else if (art === 'rim') {
    const drei = hat('threerim.driveDb');
    const s = halbton(w('drum.tuneSemitones', 0));
    const d = w('drum.decayScale', 1);
    const teile = drei ? [[220, 0.55, 0.06], [500, 1, 0.045], [1000, 0.75, 0.03]] : [[480, 0.65, 0.068], [1640, 0.35, 0.031]];
    const summe = teile.reduce((a, x) => a + x[1], 0);
    const t60 = (drei ? 0.075 : 0.068) * d;
    for (const [f, g, z] of teile) m.toene.push({ hz: () => f * s, h: (t) => g / summe * abkling(t, z * d) * (drei ? abkling(t, t60) : 1), form: 1 });
    if (!drei) m.rausch = (t) => 0.12 * abkling(t, 0.013 * d);
    m.druck = w('threerim.driveDb', 0);
    ende('drum.decayScale', t60 / d);
    const mitte = drei ? 500 : 480;
    const g = drei ? 1 : 0.65;
    m.ton = { hz: () => mitte * s, grund: mitte * s, dauer: 0.02, griffe: [{ name: 'Stimmung', t: 0.03, hz: mitte * s, y: { id: 'drum.tuneSemitones', wertVon: (f) => zuHalbton(f / mitte) } }] };
    m.klang = { von: 60, bis: 16000, linien: teile.map(([f, p]) => ({ hz: f * s, pegel: p })),
      kurve: drei ? (x) => hp(x, 300 * Math.min(s, 2), 0.707) : (x) => 0.12 * hp(x, 3400, 0.7),
      griffe: [{ name: 'Stimmung', hz: mitte * s, linie: g, x: { id: 'drum.tuneSemitones', wertVon: (x) => zuHalbton(x / mitte) } }] };
  } else if (art === 'glocke') {
    const s = halbton(w('drum.tuneSemitones', 0));
    const d = w('drum.decayScale', 1);
    const h = (g) => (t) => g * (0.62 * abkling(t, 0.055 * d) + 0.38 * abkling(t, 0.49 * d));
    m.toene.push({ hz: () => 800 * s, h: h(0.5), form: 3 }, { hz: () => 540 * s, h: h(0.5), form: 3 });
    ende('drum.decayScale', 0.49);
    m.ton = { hz: () => 800 * s, grund: 540 * s, dauer: 0.2, griffe: [{ name: 'Stimmung', t: 0.18, hz: 800 * s, y: { id: 'drum.tuneSemitones', wertVon: (f) => zuHalbton(f / 800) } }] };
    m.klang = { von: 150, bis: 16000, linien: [1, 3, 5].flatMap((k) => [540, 800].map((f) => ({ hz: f * s * k, pegel: bp(f * s * k, 760, 1.4) / k }))),
      kurve: (x) => bp(x, 760, 1.4),
      griffe: [{ name: 'Stimmung', hz: 800 * s, linie: bp(800 * s, 760, 1.4), x: { id: 'drum.tuneSemitones', wertVon: (x) => zuHalbton(x / 800) } }] };
  } else if (hat('metal.highpassHz')) { // Hats und Becken aus der Blechtafel
    const s = halbton(w('metal.tuneSemitones', 0));
    const t60 = w('drum.decayT60Seconds', 0.3);
    const halt = w('metal.holdMs', 0) / 1000;
    const ecke = w('metal.highpassHz', 5200);
    const zweite = w('metal.table', 0) >= 0.5;
    const liste = art === 'hat' ? BLECH.offen : zweite ? BLECH.ride : BLECH.crash;
    const oben = Math.max(...liste.map((x) => x[1]));
    m.rausch = (t) => (t < halt ? 1 : abkling(t - halt, t60));
    ende('drum.decayT60Seconds', 1, halt);
    m.weitere.push({ kennung: 'halt', id: 'metal.holdMs', t: halt, hoch: 0.94, wertVon: (t) => t * 1000 });
    m.klang = { von: 100, bis: 16000, linien: liste.map(([f, p]) => ({ hz: f * s, pegel: 0.9 * p / oben * hp(f * s, ecke, 0.707) })),
      kurve: (x) => hp(x, ecke, 0.707) * tp(x, 14400 * s, 0.707),
      griffe: [{ name: 'Low-Cut', hz: ecke, x: { id: 'metal.highpassHz', wertVon: (x) => x } }] };
  } else { // Hats und Becken aus der Metallbank
    const bauart = w('metal.circuit', 0) >= 0.5 ? 1 : 0;
    const s = halbton(w('metal.tuneSemitones', 0));
    if (art === 'hat') {
      const t60 = w('hat.decayT60Seconds', 0.3);
      m.rausch = (t) => abkling(t, t60);
      ende('hat.decayT60Seconds', 1);
      const marke = bauart ? 437 * 17 : 522.7 * 13; // der Teilton in der Mitte der Resonanz
      m.klang = { kurve: bauart ? (x) => bp(x, 7120, 6) + 0.3 * hp(x, 7000, 0.7) : (x) => bp(x, 7100, 2.5) * hp(x, 5700, 0.7) / 0.85,
        griffe: [{ name: 'Metall', hz: marke * s, x: { id: 'kit:metal.tuneSemitones', wertVon: (x) => zuHalbton(x / marke) } }] };
    } else {
      const d = w('drum.decayScale', 1);
      const farbe = w('cymbal.tone', 0.5);
      const tief = Math.min(1, 2 * (1 - farbe));
      const spitze = Math.min(1, 2 * farbe);
      const zeiten = bauart ? [1.4, 0.9, 0.06] : [1.55, 0.82, 0.164];
      const [gt, gm] = bauart ? [0.6, 0.5] : [0.65, 1];
      const zweig = (t, zeit) => { const e = 1.5 * abkling(t, zeit * d); return e - 4 / 27 * e ** 3; };
      m.rausch = (t) => (gt * tief * zweig(t, zeiten[0]) + gm * zweig(t, zeiten[1]) + 0.4 * spitze * zweig(t, zeiten[2])) / (gt * tief + gm + 0.4 * spitze);
      ende('drum.decayScale', zeiten[1]);
      const q = bauart ? [6, 6] : [2.1, 2.5];
      m.klang = { kurve: (x) => (gt * tief * bp(x, 3440, q[0]) + gm * bp(x, 7110, q[1]) + spitze * (bauart ? bp(x, 7120, 6) : hp(x, 10500, 1.2)) * 0.6) / 1.3,
        griffe: [{ name: 'Farbe', hz: 3440 * (10500 / 3440) ** farbe, x: { id: 'cymbal.tone', wertVon: (x) => Math.log(x / 3440) / Math.log(10500 / 3440) } }] };
    }
    const kurve = m.klang.kurve;
    Object.assign(m.klang, { von: 100, bis: 16000,
      linien: METALL[bauart].flatMap((f) => [5, 7, 9, 13, 17].map((k) => ({ hz: f * s * k, pegel: 0.8 * kurve(f * s * k) }))).filter((l) => l.hz < 16000) });
  }
  return m;
}

const RAUSCHEN = Float32Array.from({ length: 4096 }, (_, i) => 2 * streuwert(i) - 1);

/** Die Kennlinie des Drucks, auf gleiche Höhe eines vollen Ausschlags gestellt. */
export function gedrueckt(x, db, art = 'soft') {
  if (!(db > 0)) return x;
  const g = 10 ** (db / 20);
  return kennlinie(art, g * x) / Math.max(kennlinie(art, g), -kennlinie(art, -g));
}
/** Der Former der Tonstimmen an der Phase `u` (in Perioden): Dreieck, verstärkt, gekappt und zum Sinus gerundet; 1 ist der reine Sinus. */
export function former(u, form = 1) {
  const p = u + 0.25 - Math.floor(u + 0.25);
  return Math.sin(Math.PI / 2 * klemme(form * (1 - 4 * Math.abs(p - 0.5)), -1, 1));
}
/** Zuletzt gerechnete Teiltöne: Beim Ziehen fragt jedes Bild der Trommel danach, und nur Former und Druck ändern sie. */
const gemerkt = new Map();
/** Die ersten `n` Teiltöne einer Schwingung nach Former und Druck, der stärkste ist 1. Nur zum Lesen. */
export function obertoene(form, db, art = 'soft', n = 14) {
  const wer = `${form}|${db}|${art}|${n}`, da = gemerkt.get(wer);
  if (da) return da;
  const N = 96;
  const y = Array.from({ length: N }, (_, i) => gedrueckt(former(i / N, form), db, art));
  const p = Array.from({ length: n }, (_, k) => {
    let a = 0;
    let b = 0;
    for (let i = 0; i < N; i += 1) { const w = 2 * Math.PI * (k + 1) * i / N; a += y[i] * Math.cos(w); b += y[i] * Math.sin(w); }
    return 2 / N * Math.hypot(a, b);
  });
  const hoch = Math.max(...p, 1e-6), aus = Object.freeze(p.map((x) => x / hoch));
  if (gemerkt.size >= 32) gemerkt.clear();
  gemerkt.set(wer, aus);
  return aus;
}

/** Schwingung und Hülle über `dauer` Sekunden an `zahl` Stellen; die Phase ist das Integral der Tonfahrt. */
export function wellenzug(m, dauer, zahl) {
  const y = new Float32Array(zahl);
  const huelle = new Float32Array(zahl);
  const dt = dauer / (zahl - 1);
  const phasen = m.toene.map(() => 0);
  // Schnelle Töne brauchen Zwischenschritte: höchstens ein Sechzehntel einer Schwingung je Schritt.
  const fein = Math.min(32, Math.max(1, Math.ceil(dt * 16 * Math.max(1, ...m.toene.map((x) => x.hz(dauer * 0.2))))));
  // Die einfachen Schläge bringen ihren Druck und ihre Wellen selbst mit (`einfach-modell.js`).
  const forme = m.forme ?? ((v) => gedrueckt(v, m.druck, m.druckArt)), korn = m.rauschForm ?? ((v) => v);
  for (let i = 0; i < zahl; i += 1) {
    const t = i * dt;
    let s = 0;
    let h = 0;
    m.toene.forEach((x, k) => {
      const a = x.h(t);
      s += a * (x.welle ? x.welle(phasen[k]) : former(phasen[k], x.form));
      h += a;
      for (let q = 0; q < fein; q += 1) phasen[k] = (phasen[k] + x.hz(t + (q + 0.5) / fein * dt) * dt / fein) % 1;
    });
    const r = m.rausch?.(t) ?? 0;
    const klick = m.klick?.(t) ?? 0;
    y[i] = klemme(forme(s + r * korn(RAUSCHEN[(i * 7) & 4095])) + klick, -1, 1);
    huelle[i] = m.decke ? m.decke(t) : klemme(forme(h + r), 0, 1);
  }
  return { y, huelle };
}

/** Nur die Hülle desselben Schlags, `zahl` Stellen im Abstand `dt`: Wo die Schwingung nicht zu sehen ist, muss sie niemand rechnen. */
export function huellenzug(m, dt, zahl) {
  const forme = m.forme ?? ((v) => gedrueckt(v, m.druck, m.druckArt));
  return Float32Array.from({ length: zahl }, (_, i) => { const t = i * dt; return m.decke ? m.decke(t) : klemme(forme(m.toene.reduce((s, x) => s + x.h(t), 0) + (m.rausch?.(t) ?? 0)), 0, 1); });
}

/** Das gezeigte Zeitfenster: die nächste runde Dauer, in die der Schlag bis −30 dB passt. */
export function fensterVon(m) {
  const noetig = Math.min((m.zeit?.t ?? 0.2) * 1.45, m.probe ? m.probe.dauer * 1.02 : Infinity);
  return [0.05, 0.1, 0.2, 0.4, 0.6, 1, 1.5, 2.5, 4, 6, 10].find((t) => t >= noetig) ?? 10;
}

/** Runde Marken für eine Zeitachse: höchstens fünf. */
export function zeitmarken(dauer) {
  const schritt = [0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2].find((x) => dauer / x <= 5.01) ?? 2;
  const aus = [];
  for (let t = schritt; t < dauer * 0.97; t += schritt) aus.push(Math.round(t * 1e4) / 1e4);
  return aus;
}
export const zeitText = (t) => (t < 1 ? `${Math.round(t * 1000)} ms` : `${String(Math.round(t * 100) / 100).replace('.', ',')} s`);

/** Der Schlagpegel aus Anschlag (1 bis 127) und Akzentregler (`anschlagkurve` in `bausteine.rs`); betont ab `akzentAb`. */
export const schlagpegel = (velocity, akzent, akzentAb = 120) => (Math.min(127, velocity) / 127) ** 1.4 * (0.78 + 0.22 * (velocity >= akzentAb ? klemme(akzent, 0, 1) : 0));
