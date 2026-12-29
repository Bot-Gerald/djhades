// Wer spielt was: Im Studio der Seite läuft ein Ausschnitt aus einem der drei Space-Stücke, acht Takte im Kreis. Der Besucher ändert nicht
// die Noten, er tauscht die Besetzung: Alle 18 Geräte bekommen die Noten des Stücks, seine Rhythmen und seine Längen.

import { saatAb } from './stueckton.js';

/** Die Kick eines anderen Trommelgeräts mit dem Gewicht der Kick des Stücks: so laut, so tief, so lang; gemessen, nicht geraten. */
const kick = (ton, abklingen, klick, farbe, druck, schub, tiefe = 24) => ({ 'kick.tuneHz': ton, 'drum.decayT60Seconds': abklingen, 'kick.clickAmount': klick,
  'kick.colorHz': farbe, 'kick.drive': druck, 'kick.secondPulse': schub, 'kick.attackSemitones': tiefe, 'kick.sagSemitones': 12 });
/** Styx: zwei Takte Anlauf vor dem Ende des Kreises, von der Quinte in den Grundton, und der Einschlag auf der Eins. */
const uebergang = (grundton, anlauf, einschlag) => ({ art: 'transitionfx', klang: 'styx-dunkel', raum: 0.2, teile: {
  tonriser: { takt: 7, takte: 2, ton: grundton + 24, db: anlauf, werte: { 'styx.timeBars': 3 } }, impact: { takt: 1, takte: 1, ton: grundton, db: einschlag },
} });

export const BAND = {
  // Takt 121 bis 128: der Höhepunkt. Acht Spuren, die Hymne zweimal ganz; an der Naht springt kein Regler weiter als eine fünftel Oktave.
  spacerace: { ab: 121, takte: 8, rollen: [
    { id: 'trommeln', name: ['Trommeln', 'Drums'], spuren: ['Kick', 'Clap', 'Hat geschlossen', 'Hat offen'], besetzung: [
      { art: 'clubdrums' },
      { art: 'analogdrums', klang: 'kerberos-trocken', teile: {
        kick: { von: 'Kick', db: 1, werte: kick(60, 0.72, 0.2, 9000, 0.35, 0) }, clap: { von: 'Clap', db: -7.7 },
        hatClosed: { von: 'Hat geschlossen', db: 1.2 }, hatOpen: { von: 'Hat offen', db: 6.4 },
      } },
      { art: 'lightdrums', klang: 'hypnos-knapp', teile: {
        kick: { von: 'Kick', db: 3.2, werte: kick(70, 0.6, 0.27, 8300, 0.77, 0) }, snare: { von: 'Clap', db: -18.8 },
        hatClosed: { von: 'Hat geschlossen', db: 1.7 }, hatOpen: { von: 'Hat offen', db: 7.8 },
      } },
    ] },
    { id: 'bass', name: ['Bass', 'Bass'], spuren: ['Bass'], besetzung: [
      { art: 'monosynth' },
      { art: 'stringbass', klang: 'tantalos-rollseil', db: -20.4 },
    ] },
    { id: 'figur', name: ['Figur', 'Riff'], spuren: ['Säurespur 2', 'Säure'], besetzung: [
      { art: 'acidbass' },
      { art: 'guitar', klang: 'tisiphone-wand', okt: [-1, 0], db: 1, werte: { 'sample.warmth': 0.8 } },
      { art: 'wavetable', klang: 'phlegethon-zerr-saege', okt: [-1, 0], db: -6.1 },
      { art: 'strings', klang: 'klotho-filmstich', okt: [-1, 0], db: 1.9, raum: 0.14, werte: { 'sample.warmth': 0.8, 'filter.baseHz': 5000, 'filter.lowCutHz': 40 } },
    ] },
    { id: 'melodie', name: ['Melodie', 'Melody'], spuren: ['Acid-Hymne'], besetzung: [
      { art: 'acidbass' },
      { art: 'phasesynth', klang: 'empusa-lead-irrlicht', db: -3.2, werte: { 'filter.baseHz': 1300, 'empusa.bite': 0.45 } },
      { art: 'brass', klang: 'misenos-fanfare', okt: 1, db: -0.9, raum: 0.2 },
      { art: 'keys', klang: 'elpenor-rave', okt: 1, db: 5, raum: 0.16, werte: { 'sample.releaseLayer': 0, 'filter.lowCutHz': 200 } },
      { art: 'slicer', klang: 'kokytos-chor', db: -7.5, raum: 0.2, werte: { 'slice.select': 8, 'slice.start': 0.12, 'amp.attackSeconds': 0.01 } },
    ] },
    { id: 'flaeche', name: ['Fläche', 'Pad'], an: false, ab: 1, spuren: ['Fläche'], besetzung: [
      { art: 'supersaw', lauter: 12 },
      { art: 'choir', klang: 'threnos-gross', db: -11 },
      { art: 'tutti', klang: 'hekate-streicher', db: -11.2 },
    ] },
    { id: 'dazu', name: ['Dazu', 'On top'], zugleich: true, spuren: [], besetzung: [
      { art: 'percussion', klang: 'asphodelos-hand', raum: 0.12, teile: {
        shaker: { von: ['Hat geschlossen', 'Hat offen'], db: -14, pan: 0.2 }, congaMute: { von: 'Bass', betont: 110, db: -12, pan: -0.15 },
        congaHigh: { von: 'Säurespur 2', db: -10, pan: 0.12 },
      } },
      uebergang(31, -2, -6),
    ] },
  ] },
  // Takt 85 bis 92: Säure und Sog greifen ineinander, Stab und Glitzer rufen darüber, der Bass geht von E nach Fis. Vierzehn Spuren.
  spacechase: { ab: 85, takte: 8, rollen: [
    { id: 'trommeln', name: ['Trommeln', 'Drums'], spuren: ['Kick', 'Snare', 'Clap', 'Rim', 'Hat geschlossen', 'Hat offen'], besetzung: [
      { art: 'clubdrums' },
      { art: 'analogdrums', klang: 'kerberos-trocken', teile: {
        kick: { von: 'Kick', db: -1.5, werte: kick(46, 0.28, 0.56, 4600, 1, 0.6) }, snare: { von: 'Snare', db: -12.5 }, clap: { von: 'Clap', db: 1.8 },
        rim: { von: 'Rim', db: -13.4, pan: -0.3 }, hatClosed: { von: 'Hat geschlossen', db: 0.1 }, hatOpen: { von: 'Hat offen', db: -3.9 },
      } },
      { art: 'lightdrums', klang: 'hypnos-weich', teile: {
        kick: { von: 'Kick', db: -1.6, werte: kick(54, 0.28, 0.65, 6000, 1, 0.58, 22) }, snare: { von: 'Snare', db: -7.9 }, tomHigh: { von: 'Rim', db: -25 },
        hatClosed: { von: 'Hat geschlossen', db: -1.2 }, hatOpen: { von: 'Hat offen', db: -4 },
      } },
    ] },
    { id: 'bass', name: ['Bass', 'Bass'], spuren: ['Bass'], besetzung: [
      { art: 'monosynth' },
      { art: 'stringbass', klang: 'tantalos-springseil', db: -15.2 },
    ] },
    { id: 'figur', name: ['Figur', 'Riff'], spuren: ['Säure', 'Sog'], besetzung: [
      { art: 'acidbass' },
      { art: 'guitar', klang: 'tisiphone-hand', db: 0.9, werte: { 'amp.sustain': 0.2, 'amp.decaySeconds': 0.15, 'amp.releaseSeconds': 0.04 } },
      { art: 'phasesynth', klang: 'empusa-bass-stahl', db: -9.4, werte: { 'filter.baseHz': 600, 'empusa.decaySeconds': 0.3 } },
      { art: 'strings', klang: 'klotho-ostinato', db: -7.6, raum: 0.14 },
    ] },
    { id: 'melodie', name: ['Melodie', 'Melody'], spuren: ['Stab', 'Glitzer'], besetzung: [
      { art: 'supersaw' },
      { art: 'wavetable', klang: 'phlegethon-stab', db: -13.9 },
      { art: 'brass', klang: 'misenos-achtel', db: -6.9, raum: 0.2 },
      { art: 'keys', klang: 'elpenor-stich', okt: 1, db: -7.7, werte: { 'sample.releaseLayer': 0, 'filter.lowCutHz': 200 } },
      { art: 'slicer', klang: 'kokytos-silbe', okt: -1, db: -14.7, raum: 0.22, werte: { 'slice.select': 2 } },
    ] },
    { id: 'flaeche', name: ['Fläche', 'Pad'], spuren: ['Fläche', 'Zweitstimme', 'Pulsar'], besetzung: [
      { art: 'supersaw' },
      { art: 'choir', klang: 'threnos-summen', von: ['Fläche', 'Zweitstimme'], db: -14.9 },
      { art: 'tutti', klang: 'hekate-leise', von: ['Fläche', 'Zweitstimme'], db: -16.1 },
    ] },
    { id: 'dazu', name: ['Dazu', 'On top'], zugleich: true, spuren: [], besetzung: [
      { art: 'percussion', klang: 'asphodelos-stamm', raum: 0.14, teile: {
        shaker: { von: 'Hat geschlossen', db: -14, pan: 0.2 }, congaLow: { von: 'Säure', betont: 115, db: -15, pan: -0.15 },
        bongo: { von: 'Sog', betont: 95, db: -15, pan: 0.15 },
      } },
      uebergang(28, -8, -11),
    ] },
  ] },
  // Takt 105 bis 112: zweimal der ganze Gang G, Es, B, F, die Figur ohne Lücke, Melodie, Antwort und Frauenchor darüber.
  spacedrive: { ab: 105, takte: 8, rollen: [
    { id: 'trommeln', name: ['Trommeln', 'Drums'], spuren: ['Kick', 'Clap', 'Tom mittel', 'Tom hoch', 'Hat geschlossen', 'Hat offen', 'Ride'], besetzung: [
      { art: 'clubdrums' },
      { art: 'analogdrums', klang: 'kerberos-trocken', teile: {
        kick: { von: 'Kick', db: -12.8, werte: kick(60, 0.6, 0.31, 5400, 0.84, 0.32) }, clap: { von: 'Clap', db: -11.9 },
        tomMid: { von: 'Tom mittel', db: -24 }, tomHigh: { von: 'Tom hoch', db: -27 }, hatClosed: { von: 'Hat geschlossen', db: -7.4 },
        hatOpen: { von: 'Hat offen', db: -12.2 }, cymbal: { von: 'Ride', db: -25.6 },
      } },
      { art: 'lightdrums', klang: 'hypnos-knapp', teile: {
        kick: { von: 'Kick', db: -12.2, werte: kick(68, 0.5, 0.3, 6000, 0.8, 0.2) }, snare: { von: 'Clap', db: -23.1 },
        tomLow: { von: 'Tom mittel', db: -22.4 }, tomHigh: { von: 'Tom hoch', db: -25.5 }, hatClosed: { von: 'Hat geschlossen', db: -7 },
        hatOpen: { von: 'Hat offen', db: -10.8 }, cymbal: { von: 'Ride', db: -23.8 },
      } },
    ] },
    { id: 'bass', name: ['Bass', 'Bass'], spuren: ['Gummibass'], besetzung: [
      { art: 'monosynth' },
      { art: 'stringbass', klang: 'tantalos-rollseil', db: -16.8 },
    ] },
    { id: 'figur', name: ['Figur', 'Riff'], spuren: ['Figur'], besetzung: [
      { art: 'acidbass' },
      { art: 'guitar', klang: 'tisiphone-hand', db: -4.6, raum: 0.06, werte: { 'amp.sustain': 0.2, 'amp.decaySeconds': 0.15, 'amp.releaseSeconds': 0.04 } },
      { art: 'strings', klang: 'klotho-ostinato', okt: 1, db: -13.4, raum: 0.12 },
    ] },
    { id: 'melodie', name: ['Melodie', 'Melody'], spuren: ['Melodie', 'Antwort'], besetzung: [
      { art: 'acidbass' },
      { art: 'phasesynth', klang: 'empusa-lead-irrlicht', okt: 1, db: -14.4, werte: { 'filter.baseHz': 1300, 'empusa.bite': 0.45 } },
      { art: 'brass', klang: 'misenos-fanfare', okt: 1, db: -10.9, raum: 0.2 },
      { art: 'supersaw', klang: 'elysion-horizon-hook', okt: 1, db: -17.4 },
      { art: 'keys', klang: 'elpenor-rave', okt: 1, db: -5.4, raum: 0.14, werte: { 'sample.releaseLayer': 0, 'filter.lowCutHz': 200 } },
      { art: 'slicer', klang: 'kokytos-silbe', okt: 1, db: -15.3, raum: 0.2, werte: { 'slice.select': 3, 'filter.lowCutHz': 180 } },
    ] },
    { id: 'flaeche', name: ['Fläche', 'Pad'], spuren: ['Fläche'], besetzung: [
      { art: 'wavetable' },
      { art: 'tutti', klang: 'hekate-weite', db: -16.4, raum: 0.2, werte: { 'amp.attackSeconds': 0.15, 'amp.releaseSeconds': 0.5 } },
    ] },
    { id: 'dazu', name: ['Dazu', 'On top'], zugleich: true, spuren: ['Frauenchor'], besetzung: [
      { art: 'choir', an: true },
      { art: 'percussion', klang: 'asphodelos-hand', raum: 0.12, teile: {
        shaker: { von: 'Hat geschlossen', db: -25, pan: 0.2 }, congaLow: { von: 'Tom mittel', db: -18, pan: -0.2 },
        congaHigh: { von: 'Tom hoch', db: -18, pan: 0.2 }, bongo: { von: 'Figur', betont: 110, db: -20, pan: -0.1 },
      } },
      uebergang(31, -12, -16),
    ] },
  ] },
};

const TAKT = 3840;
/** Die Aufnahme, die Kokytos singt; dieselbe wie in `aufnahmen.js`. */
const UEBUNG = Object.freeze({ id: 'uebung', pfad: 'uebungsstimme.wav', name: 'Übungsstimme', rate: 32000, frames: 88416,
  schnipsel: [0, 10304, 19072, 29376, 41440, 52064, 60448, 71072] });

/** Die Noten einer Spur im Ausschnitt, ab 0 gezählt: `[[tick, dauer, ton, staerke], …]`. */
function ausschnitt(spur, ab, lang) {
  const aus = [];
  for (let i = 0; i < spur.noten.length; i += 4) {
    const t = spur.noten[i] - ab;
    if (t >= 0 && t < lang) aus.push([t, spur.noten[i + 1], spur.noten[i + 2], spur.noten[i + 3]]);
  }
  return aus;
}

/** Dieselbe Fahrt im Ausschnitt, mit einem Punkt genau am Anfang und am Ende. `log`: Der Regler läuft in Oktaven. Ein Pegel (`linearGain`)
 *  bleibt zwischen zwei Punkten stehen, wie in der Engine. */
function fahrtIm({ ziel, punkte }, ab, lang, log) {
  const n = punkte.length, bei = (t) => {
    if (t <= punkte[0]) return punkte[1];
    for (let i = 2; i < n; i += 2) {
      if (t > punkte[i]) continue;
      const [t0, a, t1, b] = punkte.slice(i - 2, i + 2), x = ziel === 'linearGain' ? Number(t === t1) : t1 > t0 ? (t - t0) / (t1 - t0) : 1;
      return log && a > 0 && b > 0 ? a * (b / a) ** x : a + (b - a) * x;
    }
    return punkte[n - 1];
  };
  const aus = [0, bei(ab)];
  for (let i = 0; i < n; i += 2) if (punkte[i] > ab && punkte[i] < ab + lang) aus.push(punkte[i] - ab, punkte[i + 1]);
  aus.push(lang, bei(ab + lang));
  return { ziel, punkte: aus };
}

/**
 * Das Dokument des Studios für ein Stück: gebaut wie im Programm, mit allen Geräten der Band. Was zurückkommt, ist ein Projekt (Spuren,
 * ein Muster, Geräteliste); was das Programm nicht kennt, steht je Spur daneben (`echo`, `duck`, `glanz`, `zugDb`, `gruppe`, `kette`,
 * `fahrten`, `saat`, `eq`) und unter `extensions.band` die Rollen und wer sie besetzt.
 */
export function bandDokument({ stueck, katalog, band = BAND[stueck.kennung], aufnahme = UEBUNG }) {
  const lang = band.takte * TAKT, seine = new Map(stueck.spuren.map((s) => [s.name, s])), tafel = new Map(katalog.klangarten.map((k) => [k.name, k.parameter]));
  const tracks = [], liste = [], notes = [];
  const spurVon = (name) => { const s = seine.get(name); if (!s) throw new Error(`Band: Die Spur „${name}“ fehlt in ${stueck.titel}`); return s; };

  /** Ein Gerät mit seinen Spuren. `teile`: `[{ rolle, name, noten, werte, db, wege }]`, `wege` trägt die Felder einer Spur des Stücks. */
  function stelleHin(art, rolle, teile, preset) {
    const schon = liste.filter((g) => g.art === art.art && g.platz === rolle.id).length;
    const id = `g-${rolle.id}-${art.art}${schon ? `-${schon + 1}` : ''}`, gruppe = 1 + liste.length;
    // Der Pegel im Gerätefenster endet bei 0 dB. Was darüber muss, hebt der Fader des Mischers dahinter, für alle Rollen des Geräts gleich viel.
    const hoch = Math.max(...teile.map((t) => t.db)), fader = hoch > 0 ? Math.ceil(hoch) + 2 : 0;
    liste.push({ id, art: art.art, name: art.anzeigename, besitzer: 'global', rollen: teile.map((t) => ({ rolle: t.rolle, spur: `${id}/${t.rolle}` })), preset, platz: rolle.id });
    for (const t of teile) {
      const r = art.rollen.find((x) => x.rolle === t.rolle), einmal = r.spur.noteMode === 'oneShot', w = t.wege, spur = `${id}/${t.rolle}`;
      tracks.push({
        id: spur, name: t.name ?? r.anzeigename, enabled: true,
        channel: { gainDb: Math.round((t.db - fader) * 100) / 100, pan: w.pan ?? 0, effectSend: w.raum ?? 0, effects: [] },
        content: { kind: 'instrument', instrument: { name: r.klangart, ...r.spur, sampleSourceId: art.art === 'slicer' ? aufnahme.id : null,
          parameters: { ...Object.fromEntries(tafel.get(r.klangart).map((p) => [p.id, t.werte?.[p.id] ?? p.vorgabe])), ...(art.art === 'slicer' ? { schnipsel: aufnahme.schnipsel } : {}) } } },
        echo: w.echo ?? 0, duck: w.duckDb ?? 0, glanz: w.glanz ?? 0, zugDb: (w.zugDb ?? 0) + fader, gruppe: r.choke ? gruppe : 0, kette: w.kette ?? [], fahrten: t.fahrten ?? [],
        ...(w.saat ? { saat: w.saat } : {}), ...(w.eq ? { eq: w.eq } : {}),
      });
      for (const [tick, dauer, ton, staerke] of t.noten) {
        notes.push({ id: `b${notes.length + 1}`, trackId: spur, start: { tick, subTick: 0 }, duration: { tick: dauer, subTick: 0 },
          pitch: einmal && !t.eigen ? 36 : ton, velocity: staerke, releaseVelocity: 0, mode: r.spur.noteMode, ratchet: 1, originalStart: null });
      }
    }
    return id;
  }

  /** Das Original: seine Spuren, wie sie im Stück stehen. Trommeln sind ein Gerät mit vielen Spuren, sonst hat jede Spur ihr eigenes. */
  function original(art, rolle, e, ab) {
    const teile = rolle.spuren.map(spurVon).filter((s) => s.geraet === art.art).map((s) => ({
      rolle: s.rolle, name: s.name, eigen: true, noten: ausschnitt(s, ab, lang), werte: s.klang.werte, db: s.pegelDb + (e.lauter ?? 0), wege: { ...s, saat: saatAb(s, ab) },
      fahrten: (s.fahrten ?? []).map((f) => fahrtIm(f, ab, lang, tafel.get(s.klang.name).find((p) => p.id === f.ziel)?.kurve === 'log')),
    }));
    const preset = { quelle: 'eigen', kennung: stueck.titel, geaendert: false };
    return art.rollen.length > 1 ? [stelleHin(art, rolle, teile, preset)] : teile.map((t) => stelleHin(art, rolle, [t], preset));
  }

  /** Ein anderes Gerät mit den Noten des Stücks. */
  function vertretung(art, rolle, e, ab) {
    const preset = art.presets.find((p) => p.kennung === e.klang), teile = e.teile ?? { [art.rollen[0].rolle]: e };
    if (!preset) throw new Error(`Band: ${art.anzeigename} kennt den Klang „${e.klang}“ nicht`);
    return [stelleHin(art, rolle, Object.entries(teile).map(([r, t]) => {
      const fest = t.takt !== undefined, von = fest ? [] : [t.von ?? rolle.spuren].flat().map(spurVon), vor = von[0] ?? {};
      const okt = [t.okt ?? 0].flat(), seine = von.flatMap((s, i) => ausschnitt(s, ab, lang).filter((n) => n[3] >= (t.betont ?? 0))
        .map(([tick, dauer, ton, staerke]) => [tick, dauer, ton + 12 * (okt[i] ?? okt[0]), staerke]));
      // Spielen zwei seiner Spuren zugleich denselben Ton, spielt ihn hier einer, so lang wie der längere.
      const noten = fest ? [[(t.takt - 1) * TAKT, t.takte * TAKT, t.ton, 100]]
        : seine.sort((a, b) => a[0] - b[0] || a[2] - b[2] || b[1] - a[1]).filter((n, i, a) => !i || a[i - 1][0] !== n[0] || a[i - 1][2] !== n[2]);
      const wert = (k, sonst) => t[k] ?? e[k] ?? sonst;
      return { rolle: r, eigen: fest, noten, werte: { ...preset.werte[r], ...t.werte }, db: t.db,
        wege: { pan: wert('pan', vor.pan), raum: wert('raum', vor.raum), echo: wert('echo', vor.echo), duckDb: wert('duck', vor.duckDb), glanz: vor.glanz } };
    }), { quelle: 'werk', kennung: e.klang, geaendert: Object.values(teile).some((t) => t.werte) })];
  }

  const rollen = band.rollen.map((rolle) => {
    const ab = ((rolle.ab ?? band.ab) - 1) * TAKT;
    const kopf = { id: rolle.id, name: { de: rolle.name[0], en: rolle.name[1] }, an: rolle.an !== false, zugleich: Boolean(rolle.zugleich) };
    return { ...kopf, besetzung: rolle.besetzung.map((e, i) => {
      const art = katalog.geraetearten.find((a) => a.art === e.art), selbst = !e.klang;
      return { art: e.art, original: selbst, an: rolle.an !== false && (rolle.zugleich ? Boolean(e.an) : i === 0),
        geraete: selbst ? original(art, rolle, e, ab) : vertretung(art, rolle, e, ab) };
    }) };
  });

  return {
    id: 'web', name: stueck.titel, ppq: 960,
    globalSequencer: { id: 'seq', trackIds: tracks.map((t) => t.id),
      state: { patternIds: ['m1'], selectedPatternId: 'm1', playingPatternId: 'm1', chain: [], chainEnabled: false, tempoBpm: stueck.bpm } },
    decks: [], automation: [], tracks,
    sources: [{ id: aufnahme.id, name: aufnahme.name, location: aufnahme.pfad, format: { sampleRate: aufnahme.rate, frames: aufnahme.frames, channels: 1 } }],
    patterns: [{ id: 'm1', name: 'Muster 1', ownerId: 'seq', length: { tick: lang, subTick: 0 }, notes, automationIds: [] }],
    extensions: { beatgeraete: { version: 1, liste }, band: { stueck: stueck.kennung, ab: band.ab, takte: band.takte, rollen, mix: stueck.mix } },
  };
}

/** Wer zu Beginn spielt: je Rolle die Geräte, die an sind, zum Beispiel `{ trommeln: ['clubdrums'], dazu: [] }`. */
export const startwahl = (dokument) => Object.fromEntries(dokument.extensions.band.rollen.map((r) => [r.id, r.besetzung.filter((b) => b.an).map((b) => b.art)]));

/** Was bei einer Wahl klingt: die Kennungen der Spuren und die Kick, deren Schlag alles andere wegdrückt (oder `null`). */
export function klingende(dokument, wahl) {
  const { band, beatgeraete } = dokument.extensions;
  const an = new Set(band.rollen.flatMap((r) => r.besetzung.filter((b) => (wahl[r.id] ?? []).includes(b.art)).flatMap((b) => b.geraete)));
  const teile = beatgeraete.liste.filter((g) => an.has(g.id)).flatMap((g) => g.rollen);
  return { spuren: new Set(teile.map((t) => t.spur)), kick: teile.find((t) => t.rolle === 'kick')?.spur ?? null };
}

/** Dasselbe im kleinen Format eines Stücks, für `stelleStueck` in `stueckton.js`: nur die Spuren in `spuren` (Vorgabe: alle), `kick` drückt weg. */
export function bandStueck(dokument, { spuren, kick = null } = {}) {
  const { stueck, takte, mix } = dokument.extensions.band, noten = new Map();
  for (const n of dokument.patterns[0].notes) (noten.get(n.trackId) ?? noten.set(n.trackId, []).get(n.trackId)).push(n.start.tick, n.duration.tick, n.pitch, n.velocity);
  return {
    kennung: stueck, titel: dokument.name, bpm: dokument.globalSequencer.state.tempoBpm, takte, mix: { ...mix, quelle: kick },
    spuren: dokument.tracks.filter((t) => !spuren || spuren.has(t.id)).map((t) => ({
      id: t.id, name: t.name, klang: { name: t.content.instrument.name, werte: t.content.instrument.parameters }, einmal: t.content.instrument.noteMode === 'oneShot',
      gruppe: t.gruppe, saat: t.saat, eq: t.eq, pegelDb: t.channel.gainDb, pan: t.channel.pan, raum: t.channel.effectSend, echo: t.echo, glanz: t.glanz, duckDb: t.duck, zugDb: t.zugDb,
      kette: t.kette, fahrten: t.fahrten, noten: noten.get(t.id) ?? [],
    })),
  };
}
