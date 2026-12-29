/** Kanonischer Projektweg des Sequenzers. Kein DOM und kein eigener Audiokern. */
import { rolleAusMuster, notenAusRolle } from './piano-roll-quelle.js';
import { zeitEinheiten } from './schnitt-ebenen-modell.js';
import { SEQ_MAX_STIMMEN } from './protocol.js';
import { seqFamilienKopie } from './seq-varianten-familie.js';
import { seqLaengePruefen } from './seq-laenge.js';
import { seqQuellzielPruefen } from './seq-herkunft.js';
import { seqFelderZusammenfuehren } from './seq-feldkonflikte.js';
import { seqPatternName } from './seq-anzeigenamen.js';
import { nameNachKlang, sampleNameVon } from './klang-name.js';
import { notenTeilAnwenden } from './seq-schreibweg.js';
import { reglerTafel } from './geraet-katalog.js';
import { tickVonZeit } from './fahrt-abschnitt.js';
import { schleifenFuellen } from './fahrt-schleife.js';
import { aenderungAnwenden } from './seq-aenderung.js';
import { traegtTempi } from './muster-tempo.js';

/** Die Engine hat ein Schreiben quittiert, ohne den neuen Stand zu nennen. */
const UNBESTAETIGT = 'Nicht sicher gespeichert. Bitte „Neu laden“ und die letzte Änderung prüfen.';
const kopie = wert => JSON.parse(JSON.stringify(wert));
const gleich = (a, b) => JSON.stringify(a) === JSON.stringify(b);
/** Eine Kopie, deren Notenlisten Verweise auf die des Originals bleiben: für Griffe, die keine Note anfassen. Ein großes Stück
 * trägt Zehntausende Noten, alles andere zusammen ist klein. */
const kopieOhneNoten = projekt => {
  const p = kopie({...projekt, patterns:projekt.patterns.map(m => ({...m, notes:null}))});
  p.patterns.forEach((m, i) => { const alt = projekt.patterns[i]; if (Object.hasOwn(alt, 'notes')) m.notes = alt.notes; else delete m.notes; });
  return p;
};
/** Die Versionen 3 bis 9 sind dasselbe Modell. */
export const seqSchemaBekannt = version => Number.isInteger(version) && version >= 3 && version <= 9;

/** Die Regler der Gerätestimmen, wie sie die Engine je Klangart lädt. */
export const SEQ_GERAETE_REGLER = new Map(Object.entries({
  drumkick: ['drum.accentAmount', 'drum.decayT60Seconds', 'kick.attackSemitones', 'kick.clickAmount', 'kick.colorHz',
    'kick.drive', 'kick.sagSemitones', 'kick.secondPulse', 'kick.tuneHz'],
  drumsnare: ['drum.accentAmount', 'drum.tuneSemitones', 'snare.bodyDecayScale', 'snare.bodyHighpassHz',
    'snare.bodyLevel', 'snare.snappy', 'snare.tone', 'snare.wireDecayScale'],
  drumtom: ['drum.accentAmount', 'drum.decayScale', 'tom.tuneHz'],
  drumrim: ['drum.accentAmount', 'drum.decayScale', 'drum.tuneSemitones'],
  drumclap: ['clap.spread', 'clap.tailT60Seconds', 'drum.accentAmount'],
  drumbell: ['drum.accentAmount', 'drum.decayScale', 'drum.tuneSemitones'],
  drumcymbal: ['cymbal.tone', 'drum.accentAmount', 'drum.decayScale', 'metal.circuit', 'metal.tuneSemitones'],
  drumhat: ['drum.accentAmount', 'hat.decayT60Seconds', 'metal.circuit', 'metal.tuneSemitones'],
  acidladder: ['acid.accentAmount', 'acid.accentDecaySeconds', 'acid.ampDecaySeconds', 'acid.attackSeconds',
    'acid.bite', 'acid.decaySeconds', 'acid.driveArt', 'acid.driveDb', 'acid.driveTon', 'acid.envOctaves',
    'acid.filterweg', 'acid.kern', 'acid.oscillator', 'acid.overdriveDb', 'acid.scream', 'acid.slideTauSeconds',
    'acid.subLevel', 'acid.sweepSpeed', 'acid.tuneSemitones', 'acid.velocity', 'acid.waveform', 'filter.baseHz', 'filter.keyTrack', 'filter.resonance'],
  monoota: ['filter.baseHz', 'filter.keyTrack', 'filter.resonance', 'lethe.accent', 'lethe.age',
    'lethe.attackSeconds', 'lethe.bassHold', 'lethe.decaySeconds', 'lethe.driveDb', 'lethe.envOctaves',
    'lethe.feedback', 'lethe.filterAttackSeconds', 'lethe.filterDecaySeconds', 'lethe.filterEnvMode',
    'lethe.filterReleaseSeconds', 'lethe.filterSlope', 'lethe.filterSustain', 'lethe.glideMode', 'lethe.glideSeconds',
    'lethe.lfoDamping', 'lethe.lfoFilter', 'lethe.lfoPitch', 'lethe.lfoRateHz', 'lethe.lfoRestart', 'lethe.lfoSync', 'lethe.lfoWave',
    'lethe.noiseLevel', 'lethe.osc2Level', 'lethe.osc2Semitones', 'lethe.oscillator', 'lethe.phaseMode',
    'lethe.pitchEnvSeconds', 'lethe.pitchEnvSemitones', 'lethe.pulseLevel', 'lethe.pulseWidth', 'lethe.pwmDepth',
    'lethe.releaseSeconds', 'lethe.sawLevel', 'lethe.subLevel', 'lethe.subMode', 'lethe.sustain', 'lethe.swarm',
    'lethe.syncEnvSemitones', 'lethe.syncSemitones', 'lethe.tuneSemitones', 'lethe.vcaMode', 'lethe.velocityAmount'],
  vcokick: ['drum.accentAmount', 'drum.decayT60Seconds', 'vcokick.attackAmount', 'vcokick.attackHz', 'vcokick.colorHz',
    'vcokick.curveBend1', 'vcokick.curveBend2', 'vcokick.curveBend3', 'vcokick.curveBend4', 'vcokick.curveMode',
    'vcokick.curveSemitones2', 'vcokick.curveSemitones3', 'vcokick.curveSemitones4', 'vcokick.curveTime2', 'vcokick.curveTime3',
    'vcokick.curveTime4', 'vcokick.driveDb', 'vcokick.driveMode', 'vcokick.followNote', 'vcokick.highpassHz', 'vcokick.holdMs',
    'vcokick.shape', 'vcokick.snapMs', 'vcokick.snapSemitones', 'vcokick.sweepCurve', 'vcokick.sweepMs',
    'vcokick.sweepSemitones', 'vcokick.tuneHz'],
  kickrumble: ['drum.accentAmount', 'rumble.driveDb', 'rumble.duckAmount', 'rumble.lengthT60Seconds',
    'rumble.lowpassHz', 'rumble.offsetSeconds', 'rumble.returnSeconds', 'rumble.tuneHz'],
  vcosnare: ['drum.accentAmount', 'drum.tuneSemitones', 'vcosnare.bendSemitones', 'vcosnare.bodyDecayScale',
    'vcosnare.driveDb', 'vcosnare.snappy', 'vcosnare.tone', 'vcosnare.wireDecayScale'],
  roomclap: ['drum.accentAmount', 'drum.tuneSemitones', 'roomclap.bite', 'roomclap.driveDb', 'roomclap.roomAmount',
    'roomclap.roomDampHz', 'roomclap.roomHighpassHz', 'roomclap.roomPredelayMs', 'roomclap.roomT60Seconds',
    'roomclap.spread', 'roomclap.tailT60Seconds', 'roomclap.toneHz'],
  vcotom: ['drum.accentAmount', 'drum.decayScale', 'vcotom.attackAmount', 'vcotom.driveDb', 'vcotom.sweepSemitones',
    'vcotom.tuneHz'],
  threerim: ['drum.accentAmount', 'drum.decayScale', 'drum.tuneSemitones', 'threerim.driveDb'],
  tablehat: ['drum.accentAmount', 'drum.decayT60Seconds', 'metal.grit', 'metal.highpassHz', 'metal.holdMs',
    'metal.table', 'metal.tuneSemitones'],
  tablecymbal: ['drum.accentAmount', 'drum.decayT60Seconds', 'metal.grit', 'metal.highpassHz', 'metal.holdMs',
    'metal.table', 'metal.tuneSemitones'],
  bankpoly: ['amp.attackSeconds', 'amp.decaySeconds', 'amp.levelDb', 'amp.releaseSeconds', 'amp.sustain',
    'filter.baseHz', 'filter.envOctaves', 'filter.lowCutHz', 'filter.resonance', 'glide.seconds',
    'pitch.transposeSemitones', 'sample.air', 'sample.bank', 'sample.bite', 'sample.cast', 'sample.choke', 'sample.color', 'sample.colorSeconds',
    'sample.colorTarget', 'sample.dynamics', 'sample.hit', 'sample.motion', 'sample.players', 'sample.releaseLayer',
    'sample.sizeSemitones', 'sample.startMode', 'sample.syllable', 'sample.syllableLevel', 'sample.velocity',
    'sample.velocityColor', 'sample.vowel1', 'sample.vowel2', 'sample.vowel3', 'sample.vowel4', 'sample.vowelSync',
    'sample.warmth', 'sample.width', 'vibrato.cents', 'vibrato.rateHz'],
  tuttipoly: ['amp.attackSeconds', 'amp.decaySeconds', 'amp.levelDb', 'amp.releaseSeconds', 'amp.sustain',
    'filter.baseHz', 'filter.lowCutHz', 'filter.resonance', 'hekate.articulation', 'hekate.brass', 'hekate.choir',
    'hekate.impact', 'hekate.octaveDown', 'hekate.octaveUp', 'hekate.strings', 'hekate.swellBars', 'hekate.swellDepth',
    'pitch.transposeSemitones', 'sample.color', 'sample.dynamics', 'sample.motion', 'sample.players', 'sample.velocity',
    'sample.warmth', 'sample.width'],
  slicepoly: ['amp.attackSeconds', 'amp.levelDb', 'amp.releaseSeconds', 'filter.baseHz', 'filter.lowCutHz',
    'filter.resonance', 'formant.transposeSemitones', 'pitch.transposeSemitones', 'sample.velocity', 'sample.width',
    'slice.crush', 'slice.gate', 'slice.hold', 'slice.length', 'slice.loopBars', 'slice.mode', 'slice.mono',
    'slice.reverse', 'slice.select', 'slice.singers', 'slice.start', 'slice.stretch', 'slice.stutter',
    'vibrato.cents', 'vibrato.rateHz', 'voice.breath', 'voice.harmony', 'voice.harmonyLevel', 'voice.natural', 'voice.root', 'voice.rough',
    'voice.scale', 'voice.sibilance', 'voice.tune'],
  supersawpoly: ['elysion.age', 'elysion.attackSeconds', 'elysion.decaySeconds', 'elysion.detune',
    'elysion.envOctaves', 'elysion.envVelocity', 'elysion.filterAttackSeconds', 'elysion.filterDecaySeconds',
    'elysion.filterMode', 'elysion.filterSustain', 'elysion.layer', 'elysion.layerLevel', 'elysion.lfoRateHz',
    'elysion.lowCutHz', 'elysion.mischweg', 'elysion.mix', 'elysion.open', 'elysion.releaseSeconds',
    'elysion.sustain', 'elysion.transposeSemitones', 'elysion.velocity', 'elysion.vibratoCents',
    'elysion.vibratoDelaySeconds', 'elysion.width', 'filter.baseHz', 'filter.keyTrack', 'filter.resonance'],
  tensionstring: ['filter.baseHz', 'filter.resonance', 'tantalos.decaySeconds', 'tantalos.driveDb', 'tantalos.pluck',
    'tantalos.relaxSeconds', 'tantalos.spring', 'tantalos.springSync', 'tantalos.sustain', 'tantalos.tensionSemitones',
    'tantalos.width'],
  phasepoly: ['empusa.bite', 'empusa.biteSeconds', 'empusa.body', 'empusa.decaySeconds', 'empusa.rebite', 'empusa.rough',
    'empusa.shotSemitones', 'empusa.tooth', 'empusa.width', 'filter.baseHz', 'filter.resonance', 'glide.seconds'],
  wavepoly: ['amp.attackSeconds', 'amp.decaySeconds', 'amp.releaseSeconds', 'amp.sustain', 'filter.baseHz',
    'filter.envOctaves', 'filter.keyTrack', 'filter.resonance', 'glide.seconds', 'phlegethon.detune',
    'phlegethon.driveDb', 'phlegethon.filter2Amount', 'phlegethon.filter2Mode', 'phlegethon.filter2Position',
    'phlegethon.filterMode', 'phlegethon.lfo1Position', 'phlegethon.lfo1RateHz', 'phlegethon.lfo1Sync',
    'phlegethon.lfo1Wave', 'phlegethon.lfo2Depth', 'phlegethon.lfo2RateHz', 'phlegethon.lfo2Sync',
    'phlegethon.lfo2Target', 'phlegethon.lfo2Wave', 'phlegethon.mix', 'phlegethon.moveAttackSeconds',
    'phlegethon.moveDecaySeconds', 'phlegethon.movePosition', 'phlegethon.moveSustain', 'phlegethon.moveWarp',
    'phlegethon.noiseLevel', 'phlegethon.osc2Semitones', 'phlegethon.outputDriveDb', 'phlegethon.position1',
    'phlegethon.position2', 'phlegethon.subLevel', 'phlegethon.subMode', 'phlegethon.table1', 'phlegethon.table2',
    'phlegethon.unison', 'phlegethon.velocity', 'phlegethon.velocityFilter', 'phlegethon.velocityPosition',
    'phlegethon.voiceMode', 'phlegethon.warp', 'phlegethon.warpMode', 'phlegethon.width', 'pitch.transposeSemitones'],
  fxsweep: ['amp.attackSeconds', 'amp.endDb', 'amp.startDb', 'amp.tailDamp', 'amp.tailSeconds', 'filter.endHz',
    'filter.keyTrack', 'filter.lowCutHz', 'filter.mode', 'filter.resonance', 'filter.startHz', 'mod.depth',
    'mod.divEnd', 'mod.divStart', 'mod.rateEndHz', 'mod.rateStartHz', 'noise.color', 'styx.curve', 'styx.driveDb',
    'styx.hand', 'styx.shape', 'styx.timeBars', 'styx.timeSeconds', 'styx.velocityAmount', 'styx.width'],
  fxtone: ['amp.attackSeconds', 'amp.endDb', 'amp.startDb', 'amp.tailDamp', 'amp.tailSeconds', 'filter.endHz',
    'filter.lowCutHz', 'filter.resonance', 'filter.startHz', 'mod.depth', 'mod.divEnd', 'mod.divStart',
    'mod.rateEndHz', 'mod.rateStartHz', 'styx.curve', 'styx.driveDb', 'styx.hand', 'styx.timeBars',
    'styx.timeSeconds', 'styx.velocityAmount', 'styx.width', 'tone.detuneCents', 'tone.spread', 'tone.startSemitones',
    'tone.wave'],
  fximpact: ['filter.endHz', 'filter.lowCutHz', 'filter.resonance', 'filter.startHz', 'hit.body', 'hit.click',
    'hit.decaySeconds', 'hit.driveDb', 'hit.level', 'hit.pitchSeconds', 'hit.pitchSemitones', 'noise.attackSeconds',
    'noise.color', 'noise.level', 'styx.curve', 'styx.timeSeconds', 'styx.velocityAmount', 'styx.width'],
}));

/**
 * Was an einer Stimme Material ist und kein Regler: der Ausschnitt ihrer Aufnahme und die Schnipselgrenzen. Die Engine
 * liest es nur bei diesen Klangarten (`ist_material` in `kokytos_katalog.rs`, der Test vergleicht beide), und ihr
 * Klangspiegel kennt es nicht: Was dort fehlt, ist nicht gelöscht, sondern unbekannt.
 */
export const SEQ_MATERIAL = new Map([['slicepoly', ['sampleAusschnitt', 'schnipsel']]]);

/**
 * Was von den Parametern einer Stimme in die Datei darf. Eine Gerätestimme lädt die Engine nur mit Reglern ihrer Tafel
 * und nur mit Zahlen; ein fremder Schlüssel lässt das Laden des ganzen Projekts scheitern. Der Spiegel der Engine trägt
 * aber an jeder Stimme auch die alten Klangregler (`abfall`, `sustain`, `presetId: null` …).
 */
export function seqKlangParameter(name, parameter, tafel = null) {
  const erlaubt = (tafel instanceof Map ? tafel.get(name) : undefined) ?? SEQ_GERAETE_REGLER.get(name);
  const zahl = wert => typeof wert === 'number' && Number.isFinite(wert);
  const eintraege = Object.entries(parameter ?? {}), material = SEQ_MATERIAL.get(name) ?? [];
  if (!erlaubt && !eintraege.some(([kennung]) => kennung.includes('.'))) return parameter;
  return Object.fromEntries(eintraege.filter(([kennung, wert]) => material.includes(kennung)
    || ((erlaubt ? erlaubt.includes(kennung) : kennung.includes('.')) && zahl(wert))));
}

/** Ob eine Klangart eine Gerätestimme ist (Katalog oder Rückfalltafel). */
const istGeraeteKlang = (name, tafel) => (tafel instanceof Map && tafel.has(name)) || SEQ_GERAETE_REGLER.has(name);

/** Dasselbe für jede Instrumentspur eines neuen Projekts aus dem Spiegel der Engine. Verändert `projekt`. */
export function seqGeraeteKlangBereinigen(projekt, tafel = null) {
  for (const spur of projekt?.tracks ?? []) {
    const instrument = spur?.content?.instrument;
    if (instrument && (istGeraeteKlang(instrument.name, tafel)
        || Object.keys(instrument.parameters ?? {}).some(kennung => kennung.includes('.')))) {
      instrument.parameters = seqKlangParameter(instrument.name, instrument.parameters, tafel);
    }
  }
  return projekt;
}

export function seqGeraeteSpuren(projekt) {
  const liste = projekt?.extensions?.beatgeraete?.liste;
  return new Set((Array.isArray(liste) ? liste : []).flatMap(g => (Array.isArray(g?.rollen) ? g.rollen : [])
    .map(r => r?.spur).filter(spur => typeof spur === 'string')));
}

/** Trägt die Engine einen anderen Klang als den dieses Projekts, oder noch gar keinen? `traeger` ist, was
 * `klangHerkunft` nennt: der Spiegel oder der Projektkontext. Eine Engine ohne das Feld gilt als passend. */
export function seqKlangFremd(traeger, stand) {
  if (!traeger || typeof traeger !== 'object' || !Object.hasOwn(traeger, 'klangHerkunft')) return false;
  const h = traeger.klangHerkunft;
  return !(h && (h.projekt === stand?.name || (stand?.projekt?.id && h.projekt === stand.projekt.id)));
}

/**
 * Gehört der Klangstand der Engine (der Spiegel `GET /seq-projekt`) zu diesem Projekt? Die Engine nennt
 * `klangHerkunft {projekt, editRevision}` des letzten erfolgreichen Klangladens an dieser Adresse, oder `null`.
 * Gehört er zu einem anderen Projekt oder zu keinem, wird nicht gemergt.
 */
export function seqKlangHerkunftPruefen(spiegel, stand) {
  if (!seqKlangFremd(spiegel, stand)) return;
  const h = spiegel.klangHerkunft;
  const satz = h ? `Der Klang der Engine stammt aus „${seqProjektAnzeige(h.projekt)}“, nicht aus diesem Projekt`
    : 'Die Engine hat an dieser Adresse noch keinen Klang aus einem Projekt geladen';
  throw Object.assign(new SeqProjektFehler(`${satz} – nicht übernommen.`, 0, {klangHerkunft: h ?? null}),
    {code: 'klangHerkunft'});
}

/** Nur die Drahtdarstellung wird kleiner; der gelesene Editorstand bleibt ein Objekt.
 * Die Reihenfolge entspricht Note und MusicalTime im kanonischen Rust-Modell.
 * Unbekannte oder unvollständige Felder bleiben unverändert statt verloren zu gehen. */
export function projektRumpf(projekt) {
  // Ein großes Projekt hat immer Zehntausende Noten: Dann gleich dicht, statt erst alles lang zu schreiben und zu messen.
  const noten = Array.isArray(projekt?.patterns) ? projekt.patterns.reduce((n, m) => n + (m?.notes?.length ?? 0), 0) : 0;
  const normal = noten > 20000 ? null : JSON.stringify(projekt);
  if (projekt?.schema !== 'hades-project' || !seqSchemaBekannt(projekt.schemaVersion)
      || !Array.isArray(projekt.patterns) || (normal !== null && (normal.length <= 700000
        || new TextEncoder().encode(normal).length <= 2 * 1024 * 1024))) return normal ?? JSON.stringify(projekt);
  const notenFelder = ['id','trackId','start','duration','pitch','velocity','releaseVelocity','mode','ratchet','originalStart'];
  const genau = (wert, felder) => wert !== null && typeof wert === 'object' && !Array.isArray(wert)
    && Object.keys(wert).length === felder.length && felder.every(feld => Object.hasOwn(wert, feld) && wert[feld] !== undefined);
  const zeit = wert => genau(wert, ['tick','subTick']) ? [wert.tick, wert.subTick] : wert;
  return JSON.stringify({...projekt, patterns:projekt.patterns.map(muster => !Array.isArray(muster?.notes) ? muster
    : {...muster, notes:muster.notes.map(note => !genau(note, notenFelder) ? note
      : notenFelder.map(feld => ['start','duration','originalStart'].includes(feld) ? zeit(note[feld]) : note[feld]))})});
}

export function seqAdresse(adresse = 'global') {
  if (adresse === null || adresse === 'global') return 'global';
  if (typeof adresse === 'string' && /^[a-p]$/i.test(adresse)) return adresse.toLowerCase();
  throw Error('Eine Sequenzeradresse von global oder Deck A bis P wählen.');
}

/** Besitzer und Reihenfolge kommen aus dem Dokument, nie aus der Trackliste. */
export function seqBesitzer(projekt, adresse = 'global') {
  adresse = seqAdresse(adresse);
  const eigentuemer = adresse === 'global' ? projekt?.globalSequencer
    : projekt?.decks?.find(d => d.address === adresse.charCodeAt(0) - 97);
  const zustand = adresse === 'global' ? eigentuemer?.state : eigentuemer?.sequencer;
  if (!eigentuemer?.id || !zustand || !Array.isArray(zustand.patternIds)
      || !Array.isArray(eigentuemer.trackIds)) throw Error('Dieses Projekt enthält hier keinen Sequenzer.');
  const ownerSpuren = eigentuemer.trackIds.map(id => projekt.tracks.find(t => t.id === id));
  if (ownerSpuren.some(t => !t || (adresse === 'global' && t.content?.kind !== 'instrument'))) {
    throw Error('Eine Instrumentenspur des Sequenzers fehlt.');
  }
  // Ein Deck darf außerdem Audio-/Automationsspuren besitzen. Sie sind keine
  // Sequenzerstimmen und verschieben deren Reihenfolge nicht.
  const spuren = ownerSpuren.filter(t => t.content?.kind === 'instrument');
  if (!spuren.length) throw Error('Dieser Sequenzer hat keine Instrumentenspur.');
  if (spuren.length > SEQ_MAX_STIMMEN) throw Error(`Höchstens ${SEQ_MAX_STIMMEN} Instrumentenspuren sind erlaubt.`);
  const muster = zustand.patternIds.map(id => projekt.patterns.find(m => m.id === id));
  if (muster.some(m => !m || m.ownerId !== eigentuemer.id)) throw Error('Eine Musterquelle des Sequenzers fehlt.');
  return { adresse, id: eigentuemer.id, zustand, spuren, muster };
}

/**
 * `projekt` mit einer anderen Musterwahl des Sequenzers an `adresse`: `gewaehlt` wird gezeigt, `spielt` klingt, `kette`
 * schaltet die Kette. Alles andere bleibt dasselbe Objekt; ohne Unterschied kommt `projekt` selbst zurück. Gibt es die
 * Adresse oder ein genanntes Muster hier nicht, heißt es `null`.
 */
export function seqMitMusterWahl(projekt, adresse, {gewaehlt = null, spielt = null, kette = null} = {}) {
  const nr = adresse === 'global' ? -1 : (projekt?.decks ?? []).findIndex(d => d.address === adresse.charCodeAt(0) - 97);
  const alt = adresse === 'global' ? projekt?.globalSequencer?.state : projekt?.decks?.[nr]?.sequencer;
  if (!alt || [gewaehlt, spielt].some(id => id !== null && !alt.patternIds?.includes(id))) return null;
  const neu = {...alt, selectedPatternId: gewaehlt ?? alt.selectedPatternId, playingPatternId: spielt ?? alt.playingPatternId,
    chainEnabled: kette ?? alt.chainEnabled};
  if (['selectedPatternId', 'playingPatternId', 'chainEnabled'].every(k => neu[k] === alt[k])) return projekt;
  return adresse === 'global' ? {...projekt, globalSequencer: {...projekt.globalSequencer, state: neu}}
    : {...projekt, decks: projekt.decks.map((d, i) => i === nr ? {...d, sequencer: neu} : d)};
}

/**
 * Unterscheidet zwei Stände allein die Musterwahl am globalen Sequenzer (`seqMitMusterWahl`)? Dann ändert sich an Spuren, Klang und
 * Mischung nichts. Verglichen werden die Teile selbst, denn ein Stand wird nie verändert, nur ersetzt.
 */
export function nurMusterwahl(a, b) {
  const wie = (x, y, ausser) => !!x && !!y && Object.keys({...x, ...y}).every(k => ausser.includes(k) || x[k] === y[k]);
  return a === b || (wie(a, b, ['globalSequencer']) && wie(a.globalSequencer, b.globalSequencer, ['state'])
    && wie(a.globalSequencer.state, b.globalSequencer.state, ['selectedPatternId', 'playingPatternId', 'chainEnabled']));
}

// Was eine Quelle aus den Listen des Stands rechnet, gilt, solange es die Liste gibt: Ein Stand wird nie verändert, nur
// ersetzt. Wer zwischen Mustern und Spuren wechselt, rechnet darum nichts zweimal.
const rollenNoten = new WeakMap(), hoechsteNr = new WeakMap(), spurAnsichten = new WeakMap();
/** Je Kennung ohne ihre Nummer (`seq-note:<muster>:`) die höchste Nummer einer Notenliste. */
function nummernVon(noten) {
  let je = hoechsteNr.get(noten);
  if (je) return je;
  hoechsteNr.set(noten, je = new Map());
  for (const { id } of noten) {
    const ab = id.lastIndexOf(':') + 1, nr = Number(id.slice(ab));
    if (ab && Number.isSafeInteger(nr) && nr > (je.get(id.slice(0, ab)) ?? 0)) je.set(id.slice(0, ab), nr);
  }
  return je;
}
/** Eine Spur mit dem, was nur die Ansichten brauchen; der Pfad des Samples bleibt im Dokument. */
function spurAnsicht(spur, sampleName, geraetId) {
  const alt = spurAnsichten.get(spur);
  if (alt && alt.sampleName === sampleName && alt.geraetId === geraetId) return alt;
  const neu = {...spur, sampleName, geraetId};
  spurAnsichten.set(spur, neu); return neu;
}

export function seqQuelle(stand, platz, trackId = null, idBasis = 'seq-note') {
  if (!stand?.projekt || !stand.revision || !stand.name) throw Error('Zuerst ein Sequenzerprojekt öffnen.');
  const besitzer = seqBesitzer(stand.projekt, stand.adresse);
  if (!Number.isInteger(platz) || platz < 0 || platz >= besitzer.muster.length) throw Error('Dieser Musterplatz fehlt.');
  trackId ??= besitzer.spuren.find(t => t.enabled)?.id ?? besitzer.spuren[0]?.id;
  if (!besitzer.spuren.some(t => t.id === trackId)) throw Error('Die gewählte Stimme gehört nicht zu diesem Sequenzer.');
  // Ohne Tiefkopie: Der Stand wird nie verändert, nur ersetzt; die Ansichten kopieren ihre Rolle selbst.
  const muster = besitzer.muster[platz];
  const prefix = `${idBasis}:${muster.id}`, vorn = `${prefix}:`;
  // `original` als Verweis: Der Stand wird nie verändert, nur ersetzt.
  const {ppq} = stand.projekt, alt = rollenNoten.get(muster.notes);
  const rolle = rolleAusMuster(muster, ppq, trackId, prefix, {verweis: true, fertig: alt?.ppq === ppq ? alt.noten : null});
  if (rolle.noten !== alt?.noten) rollenNoten.set(muster.notes, {ppq, noten: rolle.noten});
  rolle.zaehler = Math.max(0, ...stand.projekt.patterns.map(m => nummernVon(m.notes).get(vorn) ?? 0));
  // Die Quelle begleitet die Geste.
  Object.assign(rolle, {
    seqProjektId: stand.projekt.id, seqMusterId: muster.id,
    seqOriginalNoten: muster.notes, seqOriginalLaenge: muster.length,
  });
  // Das Gerät je Spur steht in der Geräteliste: Eine Spur, die ein Gerät von einem älteren Stand übernommen hat, trägt
  // ihre alte Kennung (`s4` statt `geraet:<id>:clap`).
  const geraete = new Map();
  for (const g of stand.projekt.extensions?.beatgeraete?.liste ?? []) for (const r of g?.rollen ?? []) if (r?.spur) geraete.set(r.spur, g.id);
  return {
    projekt: stand.name, revision: stand.revision, editRevision: stand.projekt.editRevision,
    ppq: stand.projekt.ppq, adresse: stand.adresse, platz, muster,
    ziel: { muster: muster.id }, spuren: besitzer.spuren.map(spur => {
      return spurAnsicht(spur, sampleNameVon(stand.projekt, spur), geraete.get(spur.id) ?? null);
    }), trackId, rolle, imStueck: spielendeSpuren(stand.projekt),
  };
}

const spielendJe = new WeakMap();
/** Die Kennungen der Spuren, die in irgendeinem Muster des Projekts Noten haben. Eine Notenliste wird nie verändert, nur
 * ersetzt; gezählt wird jede einmal. */
export function spielendeSpuren(projekt) {
  const alle = new Set();
  for (const { notes } of projekt?.patterns ?? []) {
    let da = spielendJe.get(notes);
    if (!da) spielendJe.set(notes, da = new Set(notes.map(n => n.trackId)));
    for (const id of da) alle.add(id);
  }
  return alle;
}

export function seqNotenWunsch(stand, platz, rolle) {
  const quelle = seqQuelle(stand, platz, rolle.trackId);
  if (rolle.seqProjektId !== stand.projekt.id || rolle.seqMusterId !== quelle.muster.id
      || rolle.ppq !== quelle.ppq || !gleich(rolle.seqOriginalNoten, quelle.muster.notes)
      || !gleich(rolle.seqOriginalLaenge, quelle.muster.length)) {
    throw Error('Die Notenquelle wurde inzwischen geändert. Projekt neu laden; die eigenen Noten bleiben erhalten.');
  }
  const erlaubteSpuren = new Set(quelle.spuren.map(s => s.id));
  const noten = notenAusRolle(rolle);
  if (noten.some(n => !erlaubteSpuren.has(n.trackId))) throw Error('Eine Note gehört zu einem anderen Sequenzer.');
  return { tat: 'notenSetzen', ziel: quelle.ziel, geltung: 'quelle', noten };
}

/**
 * Eine Herkunft ist keine Erlaubnis, die aktuelle Datei als alte Revision auszugeben.
 * Gebunden wird an den musikalischen Bearbeitungsstand (`editRevision`), nicht an die
 * Dateirevision.
 */
export function seqQuellbereichPruefen(stand, ziel) {
  const z=seqQuellzielPruefen(ziel);
  if (stand.name!==z.projekt || stand.projekt.id!==z.projektId || stand.projekt.ppq!==z.ppq || stand.adresse!==z.adresse) {
    throw Error(`Die Notenquelle ${z.projekt} ist hier nicht geöffnet: anderes Projekt, andere Zeitbasis oder andere Adresse. Die gerenderte Fassung bleibt unverändert.`);
  }
  if (stand.projekt.editRevision!==z.editRevision) {
    throw Error(`Die Notenquelle ${z.projekt} wurde inzwischen bearbeitet (Bearbeitungsstand ${stand.projekt.editRevision} statt ${z.editRevision}). Die gerenderte Fassung bleibt unverändert.`);
  }
  const o=seqBesitzer(stand.projekt,z.adresse), platz=o.muster.findIndex(m=>m.id===z.muster), m=o.muster[platz];
  if (!m || zeitEinheiten(z.end)>zeitEinheiten(m.length) || z.spuren.some(id=>!o.spuren.some(t=>t.id===id))) {
    throw Error('Der festgehaltene Muster- oder Spurbereich fehlt in dieser Quelle.');
  }
  return {platz,stimme:Math.max(0,o.spuren.findIndex(t=>z.spuren.includes(t.id))),bereich:{start:z.start,end:z.end}};
}

/** Eine Länge ist eine musikalische Zeit; bestehende Noten werden nie gekürzt. Was im Muster schwingt, füllt auch neue Takte. */
export function seqMusterLaenge(projekt, adresse, platz, laenge) {
  seqLaengePruefen(laenge);
  const muster = seqBesitzer(projekt, adresse).muster[platz];
  if (!muster || zeitEinheiten(laenge) <= 0n) throw Error('Eine gültige Musterlänge wählen.');
  const ende = zeitEinheiten(laenge);
  if (muster.notes.some(n => zeitEinheiten(n.start) >= ende)) throw Error('Hinter dem neuen Musterende liegen noch Noten.');
  if (projekt.automation) projekt.automation = schleifenFuellen(projekt, muster.id, tickVonZeit(laenge));
  muster.length = kopie(laenge);
  return projekt;
}

/** Dieselbe Regel für die Schlange des Schreibwegs: eine neue Fassung, das übergebene Projekt bleibt. */
export function seqMitMusterLaenge(projekt, adresse, platz, laenge) {
  const muster = seqBesitzer(projekt, adresse).muster[platz];
  return seqMusterLaenge({...projekt, patterns:projekt.patterns.map(m => m === muster ? {...m} : m)}, adresse, platz, laenge);
}

/**
 * Übernimmt nur den tatsächlich gespiegelten Klang, keine Rasterprojektion.
 * Die Besitzerliste adressiert Stimme i. Freie Noten, Muster-IDs, Längen,
 * Transport und nicht auslesbare Spielweisen bleiben im bestehenden Dokument.
 */
export function mergeSeqKlangSnapshot(projekt, snapshot, adresse = 'global', nurSamples = null, {tafel = null, aufProbe = [], nurAn = false} = {}) {
  const p = kopie(projekt), ziel = seqBesitzer(p, adresse), quelle = seqBesitzer(snapshot, adresse);
  const geraeteSpuren = seqGeraeteSpuren(p);
  if (quelle.spuren.length < ziel.spuren.length && !nurAn) {
    throw Error('Die Anzahl der Instrumentenspuren passt nicht zum geöffneten Sequenzerprojekt.');
  }
  // Alte, lediglich aufgefüllte 16er-Snapshots erweitern kein kleines Projekt. Ab Spur 17 gehört dagegen auch eine wieder
  // ausgeschaltete Spur zur Datei.
  const breite = nurSamples ? Math.max(ziel.spuren.length, ...nurSamples.map(i => i + 1))
    : nurAn ? Math.max(ziel.spuren.length, quelle.spuren.findLastIndex(t => t.enabled) + 1)
    : quelle.spuren.length > 16 || quelle.spuren.slice(ziel.spuren.length).some(t => t.enabled)
      ? quelle.spuren.length : ziel.spuren.length;
  if (!Number.isInteger(breite) || (breite > quelle.spuren.length && !nurAn) || (nurSamples
    && nurSamples.some(i => !Number.isInteger(i) || i < 0))) throw Error('Die gewählte Sample-Stimme fehlt.');
  const ids = new Set();
  function sammle(wert) {
    if (!wert || typeof wert !== 'object') return;
    if (typeof wert.id === 'string') ids.add(wert.id);
    Object.values(wert).forEach(sammle);
  }
  // Freie Kennungen braucht nur eine neue Spur (`neueId`, unten).
  if (breite > ziel.spuren.length) sammle(p);
  function neueId(basis) {
    let id = basis, suffix = 0;
    while (ids.has(id)) id = `${basis}:${++suffix}`;
    ids.add(id); return id;
  }
  const owner = ziel.adresse === 'global' ? p.globalSequencer
    : p.decks.find(d => d.id === ziel.id);
  for (let i = ziel.spuren.length; i < breite; i++) {
    const live = quelle.spuren[i], id = neueId(`${ziel.id}:track:${i}`);
    const track = {...kopie(live), id, deckId:ziel.adresse === 'global' ? null : ziel.id};
    if (nurSamples) {
      // Neue Zwischenplätze dürfen keine fremden, nicht übernommenen Samples
      // referenzieren. Die adressierte Sampleübernahme füllt nur ihre Ziele.
      Object.assign(track.content.instrument, {name:'stumm',sampleSourceId:null,parameters:{}});
    }
    const neuesInstrument = track.content?.instrument;
    if (neuesInstrument) neuesInstrument.parameters = seqKlangParameter(neuesInstrument.name, neuesInstrument.parameters, tafel);
    // Snapshot-Inserts sind keine Klangregler. Keine fremden Effekt-IDs übernehmen.
    if (track.channel) track.channel.effects = [];
    p.tracks.push(track); owner.trackIds.push(id); ziel.spuren.push(track);
    const root = p.arrangements?.find(a => a.id === p.rootArrangementId);
    root?.trackIds.push(id);
    p.routes ??= [];
    p.routes.push({id:neueId(`${id}:route`), from:{kind:'track',id},
      to:{kind:ziel.adresse === 'global' ? 'globalSequencer' : 'deck',id:ziel.id},
      gainDb:0,enabled:true,preFader:false});
  }
  p.sources ??= [];
  const quellenIds = new Map();
  function sampleQuelle(id) {
    if (id === null || id === undefined) return null;
    if (quellenIds.has(id)) return quellenIds.get(id);
    const original = snapshot.sources?.find(s => s.id === id);
    if (!original) throw Error('Die gespiegelte Samplequelle fehlt.');
    const gleiche = p.sources.find(s => s.location === original.location);
    if (gleiche) { quellenIds.set(id, gleiche.id); return gleiche.id; }
    const source = kopie(original);
    let suffix = 0;
    while (p.sources.some(s => s.id === source.id)) source.id = `${id}:${++suffix}`;
    quellenIds.set(id, source.id);
    if (source.origin?.kind === 'derived') source.origin.sourceIds = source.origin.sourceIds.map(sampleQuelle);
    p.sources.push(source);
    return source.id;
  }
  /** Die Kanalregler des Spiegels. `geraet`: eine Gerätespur — ihr Pegel gehört dem Gerätefenster, und was der
   * Spiegel nicht trägt, wird nicht angelegt (die Spur bleibt sonst bytegleich zur Datei). */
  function kanalUebernehmen(track, live, geraet = false, probe = false) {
    if (!live.channel) return;
    track.channel ??= {};
    for (const key of ['gainDb', 'eq', 'isolator', 'effectSend']) {
      if ((geraet && key === 'gainDb') || (probe && (key === 'gainDb' || key === 'effectSend'))) continue;
      if (live.channel[key] !== undefined) track.channel[key] = kopie(live.channel[key]);
    }
    if (live.channel.filter) {
      track.channel.filter = {...track.channel.filter};
      for (const key of ['position', 'resonance', 'kind']) {
        if (live.channel.filter[key] !== undefined) track.channel.filter[key] = live.channel.filter[key];
      }
    }
    if (geraet && !live.channel.legacyParameters) return;
    track.channel.legacyParameters = {...track.channel.legacyParameters, ...kopie(live.channel.legacyParameters ?? {})};
  }
  ziel.spuren.forEach((track, i) => {
    const live = quelle.spuren[i], instrument = track.content.instrument;
    if (!live) return;
    const klang = live.content.instrument, probe = !nurSamples && aufProbe.includes(i);
    if (geraeteSpuren.has(track.id)) {
      // Klang, Schalter und Pegel bleiben, wie sie in der Datei stehen; ein Sample gehört nie auf eine Gerätestimme.
      if (!nurSamples) kanalUebernehmen(track, live, true, probe);
      return;
    }
    if (probe) { kanalUebernehmen(track, live, false, true); return; }
    if (nurSamples) {
      if (!nurSamples.includes(i)) return;
      instrument.sampleSourceId = sampleQuelle(klang.sampleSourceId);
      instrument.parameters = {...instrument.parameters};
      if (Object.hasOwn(klang.parameters, 'sampleAusschnitt')) instrument.parameters.sampleAusschnitt = kopie(klang.parameters.sampleAusschnitt);
      else delete instrument.parameters.sampleAusschnitt;
      if (Object.hasOwn(klang.parameters, 'sampleTonhoehe')) instrument.parameters.sampleTonhoehe = klang.parameters.sampleTonhoehe;
      instrument.parameters = seqKlangParameter(instrument.name, instrument.parameters, tafel);
      // Ein neu aufgelegtes Sample auf einer ausgeschalteten Stimme muss
      // auch im Projekt eingeschaltet werden, sonst bliebe der Render still.
      if (klang.sampleSourceId) track.enabled = live.enabled;
      return;
    }
    // Eine Stimme, die ihre Aufnahme selbst liest: Der Spiegel nennt weder Quelle noch Ausschnitt. Beides bleibt,
    // wie es in der Datei steht.
    const material = klang.name === instrument.name && SEQ_MATERIAL.has(klang.name);
    const vorher = {name:instrument.name, parameters:instrument.parameters};
    instrument.name = klang.name;
    if(snapshot.extensions?.seqArbeitsplatz?.spielweisenGespeichert===true) {
      for(const key of ['voiceMode','voiceLimit','glideMs']) instrument[key]=kopie(klang[key]);
    }
    instrument.chokeGroup = klang.chokeGroup;
    instrument.noteMode = klang.noteMode;
    if (!material || klang.sampleSourceId) instrument.sampleSourceId = sampleQuelle(klang.sampleSourceId);
    // Für eine Gerätestimme heilt das auch eine Datei, in die ein älterer Stand fremde Regler geschrieben hat.
    instrument.parameters = seqKlangParameter(instrument.name, {...instrument.parameters, ...kopie(klang.parameters)}, tafel);
    if (!material && !Object.hasOwn(klang.parameters, 'sampleAusschnitt')) delete instrument.parameters.sampleAusschnitt;
    // Heißt die Spur wie ihr alter Klang, geht der Name mit; ein selbst vergebener bleibt.
    const name = nameNachKlang(track.name, vorher, instrument);
    if (name !== null) track.name = name;
    track.enabled = live.enabled;
    kanalUebernehmen(track, live);
  });
  if (nurSamples) return p;
  // `gainDb` bleibt, wie es in der Datei steht: Der Hörpegel gehört dem Hörer, nicht dem Stück.
  if (quelle.zustand.groove) ziel.zustand.groove = kopie(quelle.zustand.groove);
  const kanalzug = snapshot.extensions?.seqArbeitsplatz?.kanalzug;
  if (kanalzug) {
    p.extensions ??= {};
    const zug = kopie(kanalzug);
    for (const i of aufProbe) {
      const kanal = ziel.spuren[i]?.channel;
      if (kanal && i < (zug.seqStimmeSend?.length ?? 0)) zug.seqStimmeSend[i] = kanal.effectSend ?? 0;
      if (kanal && i < (zug.seqStimmeGainDb?.length ?? 0)) zug.seqStimmeGainDb[i] = kanal.gainDb ?? 0;
    }
    p.extensions.seqArbeitsplatz = {...p.extensions.seqArbeitsplatz, adresse:seqAdresse(adresse), kanalzug:zug};
  }
  return p;
}

/** `konflikt` heißt: Die Engine hat einen fremden, neueren Stand gemeldet (CAS). */
export class SeqProjektFehler extends Error {
  constructor(text, status = 0, daten = null, konflikt = false) {
    super(text); this.name = 'SeqProjektFehler'; this.status = status; this.daten = daten; this.konflikt = konflikt;
  }
}

/** Ein hörbarer Stand benutzt die festgehaltenen Plannoten und den Live-Klang. */
export function seqVersionDokument(stand, kontext, name, {tafel = null} = {}) {
  if (kontext?.stabil !== true || kontext.quelle?.revision !== stand.revision) {
    throw Error('Projektkontext geändert. Vor dem Sichern erneut prüfen.');
  }
  const bindung = kontext.live?.bindung, zeitlinie = bindung?.aktiv === true && bindung.spielend === true;
  const raster = !zeitlinie && kontext.live?.raster?.laeuft === true;
  // Was die Engine trägt, gehört nur in die Version, wenn es aus diesem Projekt stammt; sonst ist die Version die Datei.
  const fremd = !raster && seqKlangFremd(kontext, stand), spielt = zeitlinie && !fremd;
  const quelle = spielt ? kontext.gespieltesProjekt : raster ? kontext.snapshot : stand.projekt;
  if (!quelle) throw Error('Die vollständige gespielte Notenquelle fehlt. Keine Version geschrieben.');
  const p = fremd ? kopie(quelle) : mergeSeqKlangSnapshot(quelle, kontext.snapshot, stand.adresse, null, {tafel});
  if (!spielt && !fremd && !traegtTempi(p, stand.adresse)) seqBesitzer(p, stand.adresse).zustand.tempoBpm = seqBesitzer(kontext.snapshot, stand.adresse).zustand.tempoBpm;
  if (raster) {
    const o=seqBesitzer(p,stand.adresse),klingt=o.muster[kontext.live.raster.klingt];
    if(!klingt)throw Error('Der gespielte Rasterplatz fehlt. Keine Version geschrieben.');
    o.zustand.playingPatternId=klingt.id;o.zustand.tempoBpm=kontext.live.raster.bpm;
  }
  p.name = name;
  // Aus einem Rasterstand stammt `p` aus dem Spiegel; dessen Herkunftsfeld gehört nicht in die Datei.
  delete p.klangHerkunft;
  p.extensions ??= {};
  p.extensions.seqVersion = {quelle:kopie(kontext.quelle),gespielt:fremd ? null : kopie(bindung ?? null),
    raster:kopie(kontext.live.raster??null),klangRevision:kontext.live.klangRevision,adresse:stand.adresse};
  seqFamilienKopie(p,stand,'variant');
  p.id = `sequenzer:${crypto.randomUUID()}`;
  p.editRevision = 0;
  return p;
}

/** Die Projektliste und die Kontextzeile benutzen dieselbe Übersetzung. */
export function seqProjektAnzeige(name) {
  return String(name ?? '').replace(/^(Sequenzer|Version) (\d{4})-(\d{2})-(\d{2}) (\d{2})-(\d{2})-\d{2}-\w+$/,
    (_ganz, art, jahr, monat, tag, std, min) => `${art === 'Sequenzer' ? 'Beat' : 'Version'} · ${tag}.${monat}.${jahr} · ${std}:${min}`);
}

/** Der eigene Name des Musters, sonst „Muster 1“ bis „Muster 8“ (der Platz, auf dem die Kennung in diesem Projekt
 * steht; `seqPatternName` entscheidet). Eine Kennung, die hier nicht steht (anderes Projekt), bekommt keinen Namen —
 * sie erscheint nie im Text, nur im Titel (`seqKontextTitel`). `plaetze` darf Kennungen oder `{id, name}` enthalten. */
function seqMusterName(kennung, plaetze) {
  const muster = plaetze.map((p) => (typeof p === 'string' ? { id: p } : p));
  return kennung && muster.some((m) => m?.id === kennung) ? seqPatternName(kennung, muster) : null;
}

/** Was in der Kontextzeile steht: Namen und Plätze, nie Kennungen. `plaetze` sind die Muster des offenen Projekts in
 * der Reihenfolge ihrer acht Plätze (Kennungen, oder `{id, name}`, wenn Muster eigene Namen tragen). Beide Muster
 * bleiben lesbar, auch wenn eine fremde Quelle spielt. */
export function seqKontextText({projekt, muster, bindung, spielend, raster = null, plaetze = []}) {
  const von = seqMusterName(muster, plaetze) ?? (muster ? 'ein Muster' : 'kein Muster');
  const edit = `Bearbeitet: ${projekt ? `${seqProjektAnzeige(projekt)} · ` : ''}${von}`;
  if (!spielend) return `${edit} · ${raster === null ? 'Wiedergabe angehalten' : `Gespielt: Raster-Muster ${raster + 1}`}`;
  const fremd = bindung?.projekt && bindung.projekt !== projekt;
  const quelle = fremd ? `${seqProjektAnzeige(bindung.projekt)} / ` : '';
  const spielt = fremd ? (bindung.muster ? 'ein Muster' : 'Musterkette / Plan')
    : seqMusterName(bindung?.muster, plaetze) ?? (bindung?.muster ? 'ein Muster' : 'Musterkette / Plan');
  return `${edit} · Gespielt: ${quelle}${spielt}`;
}

/** Dieselben Angaben mit ihren Kennungen, für den Titel (Tooltip) der Zeile — wer sie braucht, hält die Maus darauf. */
export function seqKontextTitel({projekt, muster, bindung, spielend}) {
  const zeilen = [];
  if (projekt) zeilen.push(`Projekt: ${projekt}`);
  if (muster) zeilen.push(`Bearbeitetes Muster: ${muster}`);
  if (spielend && bindung?.muster) {
    const fremd = bindung.projekt && bindung.projekt !== projekt;
    zeilen.push(`Gespieltes Muster: ${fremd ? `${bindung.projekt} / ` : ''}${bindung.muster}`);
  }
  return zeilen.join('\n');
}

/**
 * `klangHinweise` der Quittung von `PUT /projekt`: was das Klangladen an diesem Dokument je Spur korrigieren wird,
 * `[{spur, trackId, art, satz}]`. Die Engine nennt es nur, wenn es etwas zu sagen gibt — fehlt es, gibt es nichts (auch
 * bei einer älteren Engine).
 */
function klangHinweiseAus(daten) {
  const liste = daten?.klangHinweise;
  return Array.isArray(liste) ? liste.filter(h => h && typeof h.trackId === 'string' && typeof h.satz === 'string') : [];
}

/**
 * Quittiert die Engine genau die gesendeten Zahlen einer Werte-Tat? Fehlt ein Feld oder weicht eine Zahl ab, heißt es
 * nein. Ein muster ohne eigenen Klang legt die Engine als vollständige Kopie an (`eigenerKlangAngelegt`): auch dann
 * nein.
 */
export function werteQuittiert(rumpf, daten) {
  if (!daten || typeof daten !== 'object' || daten.eigenerKlangAngelegt === true) return false;
  if (Array.isArray(rumpf?.fahrtenAn) && rumpf.fahrtenAn.length && !rumpf.werte && !rumpf.pegelDb) {
    const an = Array.isArray(daten.fahrtenAn) ? daten.fahrtenAn : [];
    return an.length === rumpf.fahrtenAn.length && rumpf.fahrtenAn.every(id => an.includes(id));
  }
  // Die Tat nennt den ganzen Schwung, die Antwort nur ihr Muster.
  if (rumpf?.tat === 'musterSchwung') return daten.ziel?.muster === rumpf.ziel?.muster;
  // Ebenso die Kette: Die Engine schreibt genau diese Glieder oder sagt ab.
  if (rumpf?.tat === 'ketteSetzen') return true;
  if (!rumpf?.werte && !rumpf?.pegelDb) return false;
  for (const [rolle, werte] of Object.entries(rumpf.werte ?? {})) {
    for (const [kennung, zahl] of Object.entries(werte ?? {})) if (daten.werte?.[rolle]?.[kennung] !== zahl) return false;
  }
  for (const [rolle, db] of Object.entries(rumpf.pegelDb ?? {})) if (daten.pegelDb?.[rolle] !== db) return false;
  return true;
}

/** Für `JSON.stringify`: die Felder jedes Objekts nach Namen. Was der Client selbst vorwegnimmt, legt sie anders ab als die Engine. */
const nachNamen = (_feld, w) => (w && typeof w === 'object' && !Array.isArray(w) ? Object.fromEntries(Object.entries(w).sort(([a], [b]) => (a < b ? -1 : 1))) : w);

/**
 * Was an einem Projekt den Klang in der Engine bestimmt und nicht von selbst nachgezogen wird, als Text. Ausgelassen ist darum nur, was Plan
 * oder Folger tragen: Noten (`patterns`), Bahnen (`automation`), `editRevision`, Auswahl und Lauf des Sequenzers, Klang je Muster, die
 * Arbeitsplatzlage, Name und Presetherkunft der Geräte, Reglerwerte und Pegel der Gerätespuren, dazu die Züge des Mixers: Stumm, Solo, Pan,
 * Sends, Zugpegel und Ausweichen je Spur, der Vermerk der Kacheln, der eines gebauten Stücks und welche Spuren ein Muster führt. Alles andere
 * — Spuren, Instrumente, Samples, Kanäle, Summe, Master, Geräteliste — steht im Schlüssel.
 */
export function klangSchluessel(projekt) {
  if (!projekt || typeof projekt !== 'object') return null;
  const geraeteSpuren = new Set();
  for (const g of projekt.extensions?.beatgeraete?.liste ?? []) for (const r of g?.rollen ?? []) if (r?.spur) geraeteSpuren.add(r.spur);
  const tracks = (projekt.tracks ?? []).map(t => {
    const {pan: _pan, mute: _stumm, solo: _solo, effectSend: _send, ...kanal} = t?.channel ?? {};
    if (!geraeteSpuren.has(t?.id)) return {...t, channel: kanal};
    const instrument = t.content?.instrument;
    const {parameters: _werte, ...instrumentRest} = instrument ?? {};
    const {gainDb: _pegel, ...kanalRest} = kanal;
    return {...t, content: instrument ? {...t.content, instrument: instrumentRest} : t.content, channel: kanalRest};
  });
  const {patterns: _m, automation: _a, editRevision: _e, tracks: _t, name: _n, extensions, globalSequencer, ...rest} = projekt;
  const {beatgeraete, musterKlang: _k, seqArbeitsplatz: _w, besetzung: _b, stueckBau: _sb, patternSounds: _ps, ...erweiterungen} = extensions ?? {};
  const geraete = (beatgeraete?.liste ?? []).map(g => { const {preset: _p, name: _gn, ...r} = g ?? {}; return r; });
  const {selectedPatternId: _s, playingPatternId: _sp, playing: _l, mix, ...seqZustand} = globalSequencer?.state ?? {}, {spuren: _z, ...summe} = mix ?? {};
  return JSON.stringify({rest, erweiterungen, geraete, tracks, summe, seq: globalSequencer ? {...globalSequencer, state: seqZustand} : null}, nachNamen);
}

/**
 * Zwei Quellen: `datei` aus `PUT /projekt` (`klangHinweise`, mit Spurkennung) und `klang`, die Sätze aus `hinweise[]`
 * der letzten Aktivierung mit Klangladen (`"Spur 7: …"`, gezählt ab 1 wie im Rack). Derselbe Satz aus beiden Quellen
 * steht einmal da.
 *
 * Der Satz über eine fehlende Datei trägt die Art `quelle` und gilt nur, solange die Spur noch diese Datei nennt: Wer
 * ihr ein anderes Sample gibt, lädt den Klang nicht neu, und der Satz bliebe sonst stehen.
 */
export function seqKlangHinweiseJeSpur(projekt, adresse = 'global', {datei = [], klang = []} = {}) {
  let spuren = [];
  try { spuren = seqBesitzer(projekt, adresse).spuren; } catch { spuren = []; }
  const nachId = new Map(spuren.map((t, nr) => [t.id, {nr, trackId: t.id, hinweise: []}]));
  const allgemein = [];
  const dazu = (eintrag, h) => { if (!eintrag.hinweise.some(x => x.satz === h.satz)) eintrag.hinweise.push(h); };
  for (const h of datei ?? []) {
    const eintrag = nachId.get(h?.trackId);
    if (eintrag) dazu(eintrag, {art: String(h.art ?? ''), satz: h.satz, quelle: 'datei'});
  }
  for (const text of klang ?? []) {
    if (typeof text !== 'string') continue;
    const m = /^Spur (\d+): ([\s\S]*)$/.exec(text);
    const eintrag = m ? [...nachId.values()][Number(m[1]) - 1] : null;
    const datei = m ? STILL_DATEI.exec(m[2])?.[2] : undefined;
    if (eintrag && datei !== undefined && dateiDerSpur(projekt, eintrag.trackId) !== datei) continue;
    if (eintrag) dazu(eintrag, {art: datei === undefined ? '' : 'quelle', satz: m[2], quelle: 'klang'});
    else if (!allgemein.includes(text)) allgemein.push(text);
  }
  return {jeSpur: [...nachId.values()].filter(e => e.hinweise.length), allgemein};
}

/** `stiller_satz` in `server/seq_klangladen.rs`: Name der Spur, Name der Datei, und ob sie fehlt. */
const STILL_DATEI = /^„([\s\S]*)“ bleibt still\. Die Datei „([\s\S]*?)“ (fehlt|ist nicht zu lesen)/;
/** Derselbe Satz, wie er auf der Leitung steht: mit der Spur davor. */
export const seqStillerSatz = text => {
  const m = /^Spur \d+: ([\s\S]*)$/.exec(text);
  return !!m && STILL_DATEI.test(m[1]);
};
function dateiDerSpur(projekt, trackId) {
  const id = projekt?.tracks?.find(t => t.id === trackId)?.content?.instrument?.sampleSourceId;
  return projekt?.sources?.find(s => s.id === id)?.location?.split(/[\\/]/).at(-1) ?? null;
}

/**
 * Welche Spuren schweigen, weil ihre Datei fehlt, als ein Satz für das Meldeband; sonst `null`. Das Band zeigt die
 * Hinweise sonst nur an der gewählten Spur — wer ein Stück öffnet, dem ein Sample fehlt, sähe es dort nie.
 */
export function seqStilleSpuren(jeSpur) {
  const still = (jeSpur ?? []).flatMap(e => e.hinweise.filter(h => h.art === 'quelle' && h.quelle === 'klang')
    .map(h => ({nr: e.nr + 1, satz: h.satz, m: STILL_DATEI.exec(h.satz)})).filter(x => x.m));
  if (!still.length) return null;
  if (still.length === 1) return `Spur ${still[0].nr} ${still[0].satz}`;
  const was = still.every(x => x.m[3] === 'fehlt') ? 'fehlen' : 'fehlen oder sind nicht zu lesen';
  return `${still.length} Spuren bleiben still, ihre Dateien ${was}: ${still.map(x => `Spur ${x.nr} „${x.m[2]}“`).join(', ')}`;
}

/** `finde` in `audio/klangbank/mod.rs`, dahinter `fehlende_baenke`: der Suchort und der Ordner, der dort liegen soll. */
const STILL_BANK = /^Die Klangbank „[^“]+“ fehlt\. Erwartet wird der Ordner (.+)[\\/]([^\\/]+)\. Das Gerät bleibt still\.$/;
/**
 * Welche Spuren schweigen, weil ihre Klangbank nicht auf dem Rechner liegt, und welcher Ordner wohin gehört; sonst `null`. Eine Spur
 * ohne Note fehlt niemandem.
 */
export function seqStilleBaenke(projekt, jeSpur) {
  const still = (jeSpur ?? []).flatMap(e => e.hinweise.map(h => ({nr: e.nr + 1, id: e.trackId, m: STILL_BANK.exec(h.satz)})).filter(x => x.m))
    .filter(x => projekt?.patterns?.some(m => m.notes.some(n => n.trackId === x.id)));
  if (!still.length) return null;
  const name = id => projekt.tracks?.find(t => t.id === id)?.name ?? '', ordner = [...new Set(still.map(x => x.m[2]))].map(o => `„${o}“`);
  const wer = still.map(x => `Spur ${x.nr} „${name(x.id)}“`).join(' und '), viele = ordner.length > 1;
  return `${wer} ${still.length > 1 ? 'schweigen' : 'schweigt'}: ${viele ? 'Die' : 'Der'} Ordner ${ordner.join(' und ')} aus dem Klangpaket ${viele ? 'gehören' : 'gehört'} nach ${still[0].m[1]}`;
}

export const seqKlangFehlt = saetze => (saetze ?? []).find(s => /^Der Klang von [\s\S]* ließ sich nicht laden/.test(s)) ?? null;

/**
 * Was ein Griff den Verlauf gekostet hat, als Satz neben „gesichert“; sonst `null`. Passt sein Schritt nicht in den
 * Verlauf (`zuGross`) oder kennt ihn der Bearbeitungsdienst nicht (`unbekannt`), leert die Engine den Verlauf. `davor`
 * sind die Schritte vor dem Griff; ohne sie hat ein unbekannter nichts gekostet (ein eben angelegtes Projekt).
 */
export function seqVerlustSatz(wort, davor) {
  const weg = davor > 0 ? ', auch Früheres ist weg' : '';
  if (wort === 'zuGross') return `Zu groß für Rückgängig${weg}.`;
  return wort === 'unbekannt' && weg ? `Nicht zurückzunehmen${weg}.` : null;
}

/** HTTP und Quittungen bleiben injizierbar; dasselbe Modell läuft im Node-Test. */
export function erstelleSeqProjektClient({
  fetch: hole = globalThis.fetch, token = () => '', sitzung = () => null,
  aktivieren = null, idBasis = 'seq-note', katalog = () => null, fehlt = null,
  warten = ms => new Promise(weiter => setTimeout(weiter, ms)),
} = {}) {
  /** Die Reglertafel der Gerätestimmen aus dem Katalog der Engine (`GET /beatgeraete`), sonst `null` (Rückfall). */
  const tafel = () => reglerTafel(katalog?.() ?? null);
  let zustand = null;
  let konfliktEntwurf = null;
  // Was die Anzeige je Bild fragt, ohne den Konflikt zu kopieren: Revision und
  // betroffene Felder.
  let konfliktSchluessel = null;
  // Was der letzte Griff den Verlauf gekostet hat: `{name, satz}` (`seqVerlustSatz`), bis der nächste einen Schritt bekommt.
  let verlust = null;
  /** `{name, revision}`, wenn die letzte Fassung einer Datei beschädigt ist und die Engine den Stand davor geliefert hat
   * (Kopf `x-hades-project-origin`), bis es gelesen ist. `aelterBekannt`: dieselbe Beschädigung meldet sich nicht zweimal. */
  let aelter = null, aelterBekannt = null;
  let epoche = 0;
  let reihe = Promise.resolve();
  // Die Musterwahl, die noch nicht in der Datei steht: `{name, adresse, gewaehlt, spielt, kette}`. Eine Tat rechnet ihren
  // neuen Stand aus dem Stand vor ihrem Weg zur Engine.
  let wahlOffen = null;
  const mitWahl = (projekt, name, seq) => wahlOffen?.name === name && wahlOffen.adresse === seq
    ? seqMitMusterWahl(projekt, seq, wahlOffen) ?? projekt : projekt;
  /**
   * Der Stand für Aufrufer, die ihn verändern dürfen. Das Projekt wird erst kopiert, wenn jemand es wirklich liest. Der
   * Stand dahinter wird nie verändert, nur ersetzt; eine späte Kopie ist darum dieselbe wie eine frühe.
   */
  const liefere = () => {
    if (!zustand) return null;
    const {projekt, ...rest} = zustand;
    const aus = kopie(rest);
    let eigen;
    Object.defineProperty(aus, 'projekt', {enumerable:true, configurable:true,
      get: () => eigen ??= kopie(projekt), set: wert => { eigen = wert; }});
    return aus;
  };
  const wert = x => typeof x === 'function' ? x() : x;
  const adresse = (pfad, parameter = {}) => {
    const query = new URLSearchParams({token: wert(token), ...parameter});
    return `${pfad}?${query}`;
  };
  const projektAdresse = (name, format, erwartet = null) => {
    const parameter = { name, format };
    if (erwartet !== null) parameter.erwartet = erwartet;
    const session = wert(sitzung);
    if (session !== null && session !== undefined) parameter.sitzung = String(session);
    return adresse('/projekt', parameter);
  };
  /**
   * Die Engine nimmt höchstens vier Projektaufträge zugleich an. Den fünften weist sie ab, ohne etwas zu tun, und sagt es:
   * beim Schreiben 503, beim Lesen 500 „… bitte noch einmal“ (`antwort_fuer_abbruch` und `lesen` in `server/projekte.rs`).
   * Dieselbe Anfrage geht dann nach 0,5, 1, 2 und 4 s noch einmal hinaus, an dieser einen Stelle für jeden Weg: Noten,
   * Regler, Strg+Z, Effekte, Musterwahl, Klangsicherung und das Lesen davor und danach.
   */
  const PAUSEN_MS = [500, 1000, 2000, 4000];
  const belegt = (status, text, schreibt) => status === 503 || (status === 500 && !schreibt && text.includes('bitte noch einmal'));
  async function antwort(url, optionen) {
    let r = await hole(url, optionen), text = await r.text();
    for (let i = 0, begonnen = epoche; i < PAUSEN_MS.length && belegt(r.status, text, !!optionen?.method); i++) {
      await warten(PAUSEN_MS[i]);
      // Eine neue Verbindung prüft erst ihren Stand; der alte Auftrag endet mit der Absage, die er hat.
      if (begonnen !== epoche) break;
      r = await hole(url, optionen); text = await r.text();
    }
    let daten = null;
    try { daten = JSON.parse(text); } catch { /* Textabsagen gehören zum HTTP-Vertrag. */ }
    if (!r.ok) {
      if (r.status === 404 && zustand && new URLSearchParams(url.split('?')[1]).get('name') === zustand.name) fehlt?.(zustand.name);
      const konflikt = r.status === 409 && (daten?.konflikt === true
        || daten?.code === 'revisionConflict' || daten?.code === 'objectChanged');
      const satz = konflikt ? 'Das Projekt wurde inzwischen geändert. Neu laden und den Griff wiederholen.'
        : daten?.message || text || `HTTP ${r.status}`;
      throw new SeqProjektFehler(satz, r.status, daten, konflikt);
    }
    // Durch diese eine Stelle geht jede Schreibquittung. Gemeint ist nur das offene Projekt: Eine Kopie oder Version
    // beginnt mit leerem Verlauf und verliert nichts.
    if (optionen?.method && daten?.bearbeitung) {
      const name = new URLSearchParams(url.split('?')[1]).get('name');
      if (name === zustand?.name) {
        const satz = seqVerlustSatz(daten.bearbeitung, zustand.verlauf?.rueckgaengig);
        verlust = satz && {name, satz};
      }
    }
    return { daten, revision: r.headers.get('x-hades-revision'), projekt: r.headers.get('x-hades-projekt'),
      editRevision: r.headers.get('x-hades-edit-revision'), ursprung: r.headers.get('x-hades-project-origin') };
  }
  /** Der Klangstand der Engine als Projekt. Eine Absage sagt, wer abgelehnt hat. */
  // `vorlage`: "leer" oder "snapshot" beim Anlegen.
  async function spiegel(name, seq, vorlage = null) {
    try {
      return (await antwort(adresse('/seq-projekt', {name, ...(vorlage ? {vorlage} : {}),
        ...(seq === 'global' ? {} : {seqDeck:seq})}))).daten;
    } catch (e) {
      if (!(e instanceof SeqProjektFehler) || e.konflikt) throw e;
      throw new SeqProjektFehler(`Die Engine lehnt ihren Sequenzerstand ab: ${e.message}`, e.status, e.daten);
    }
  }
  async function lesen(name, seq) {
    const r = await antwort(projektAdresse(name, 'kanonisch'));
    if (!r.revision || r.revision === 'neu' || r.daten?.schema !== 'hades-project'
      || !seqSchemaBekannt(r.daten.schemaVersion) || !Number.isSafeInteger(r.daten.editRevision) || r.daten.editRevision < 0) {
      throw Error('Die Engine hat keinen bestätigten kanonischen Projektstand geliefert.');
    }
    seqBesitzer(r.daten, seq);
    if (r.ursprung === 'previous' && r.revision !== aelterBekannt) aelter = {name, revision: r.revision};
    let verlauf = null;
    try {
      const history = await antwort(projektAdresse(name, 'bearbeitung'));
      if (history.revision === r.revision) verlauf = history.daten;
    }
    catch { /* Das Dokument bleibt bedienbar, auch wenn nur die Historie fehlt. */ }
    return { name, adresse: seq, projekt: mitWahl(r.daten, name, seq), revision: r.revision,
      editRevision: r.daten.editRevision, verlauf };
  }
  /**
   * Schreibt die offene Musterwahl als Tat `musterWahl`: kein Rückgängig-Schritt, keine neue Planung, kein Lesen danach.
   * Sagt die Engine wegen eines fremden Stands ab, wird einmal gelesen und noch einmal geschrieben. Nur in `reihe`.
   */
  async function wahlSchreiben(beiNeuemStand = null) {
    const w = wahlOffen;
    if (!w || w.name !== zustand?.name || w.adresse !== zustand.adresse) return;
    for (let versuch = 0; ; versuch++) {
      const vorher = offen(), begonnen = epoche;
      let r;
      try {
        r = await antwort(projektAdresse(vorher.name, 'bearbeitung', vorher.revision), {
          method:'PUT', headers:{'Content-Type':'application/json'}, body:JSON.stringify({tat:'musterWahl',
            seqDeck:w.adresse === 'global' ? null : w.adresse, gewaehlt:w.gewaehlt, spielt:w.spielt, kette:w.kette}),
        });
      } catch (e) {
        if (e?.status === 422 && wahlOffen === w) wahlOffen = null;
        if (!e?.konflikt || versuch > 0) throw e;
        const gelesen = await lesen(vorher.name, vorher.adresse);
        if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
        zustand = {...gelesen, varianteVon:vorher.varianteVon ?? null};
        continue;
      }
      if (!r.revision) throw Error(UNBESTAETIGT);
      if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
      if (wahlOffen === w) wahlOffen = null;
      zustand = {...zustand, revision:r.revision,
        verlauf:r.daten && Number.isFinite(r.daten.rueckgaengig) ? {...zustand.verlauf, ...r.daten} : zustand.verlauf};
      if (typeof beiNeuemStand === 'function') {
        try { beiNeuemStand({vorher:vorher.revision, nachher:r.revision}); } catch { /* Ein Zuhörer hält den Auftrag nicht auf. */ }
      }
      return;
    }
  }
  /** Vor einem anderen Dokument. Scheitert es, hält es nichts auf. */
  async function wahlVorWechsel(name, seq) {
    if (!wahlOffen || (wahlOffen.name === name && wahlOffen.adresse === seq)) return;
    try { await wahlSchreiben(); } catch { /* Die Wahl ist keine Bearbeitung; das nächste Dokument wartet nicht auf sie. */ }
    wahlOffen = null;
  }
  let eingereiht = 0;
  function nacheinander(arbeit) {
    eingereiht++;
    const gestartet = epoche;
    const auftrag = reihe.then(() => {
      if (gestartet !== epoche) throw Error('Verbindung erneuert; alter Auftrag wurde nicht wiederholt.');
      return arbeit();
    });
    reihe = auftrag.catch(() => {});
    return auftrag;
  }
  function offen() {
    if (!zustand) throw Error('Zuerst ein Sequenzerprojekt öffnen.');
    if (zustand.nachladenNoetig) throw Error('Das Schreiben ist bestätigt; der neue Projektstand muss erst neu geladen werden.');
    return zustand;
  }
  /**
   * Der Stand nach einer Schreibtat aus ihrer Quittung — gerechnet, nicht gelesen. `null`, wenn etwas nicht genau zu
   * `vorher` passt; dann wird gelesen. Die Schrittliste des Verlaufs steht nicht in jeder Quittung: `listeAlt` sagt es,
   * und `verlaufListe` holt sie, wenn sie jemand ansieht.
   */
  function ausQuittung(vorher, r) {
    const {aenderung = null, ...tiefe} = r.daten ?? {};
    const name = r.projekt || r.daten?.projekt || vorher.name;
    if (!aenderung || name !== vorher.name || aenderung.vorher !== vorher.revision || aenderung.nachher !== r.revision) return null;
    let projekt;
    try { projekt = aenderungAnwenden(vorher.projekt, aenderung); seqBesitzer(projekt, vorher.adresse); }
    catch { return null; }
    if (!Number.isSafeInteger(projekt.editRevision)) return null;
    return {...vorher, varianteVon:r.daten?.varianteVon ?? vorher.varianteVon ?? null,
      projekt:mitWahl(projekt, name, vorher.adresse), revision:r.revision, editRevision:projekt.editRevision,
      verlauf:{...vorher.verlauf, ...tiefe, listeAlt:!Array.isArray(tiefe.verlauf)}, nachladenNoetig:false,
      klangHinweise:klangHinweiseAus(r.daten)};
  }
  async function schreiben(format, body, revision = null) {
    const vorher = offen();
    const begonnen = epoche;
    const r = await antwort(projektAdresse(vorher.name, format, revision ?? vorher.revision), {
      method: 'PUT', headers: {'Content-Type':'application/json'}, body: format === 'kanonisch' ? projektRumpf(body) : JSON.stringify(body),
    });
    if (!r.revision) throw Error(UNBESTAETIGT);
    if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
    // Der nächste Lesevorgang kann scheitern. Trotzdem ist der erfolgreiche
    // Schreibstand quittiert; ein Wiederholen darf nicht auf die alte CAS zielen.
    const gerechnet = ausQuittung(vorher, r);
    if (gerechnet) { zustand = gerechnet; konfliktEntwurf = null; }
    else await nachSchreibenLesen(vorher, r);
    return liefere();
  }
  /**
   * Die Teiländerung `notenAendern` für den Schreibweg (`seq-schreibweg.js`). Die Antwort trägt Revision,
   * Bearbeitungsstand und Verlaufstiefe; den neuen Stand rechnet der Client selbst wie die Engine, ohne GET. Läuft
   * nur innerhalb von `reihe`.
   */
  async function notenTeil({ziel, weg = [], setzen = []}) {
    const vorher = offen(), begonnen = epoche;
    const body = {tat:'notenAendern', ziel, geltung:'quelle', ...(weg.length ? {weg} : {}), ...(setzen.length ? {setzen} : {})};
    const r = await antwort(projektAdresse(vorher.name, 'bearbeitung', vorher.revision), {
      method:'PUT', headers:{'Content-Type':'application/json'}, body:JSON.stringify(body),
    });
    if (!r.revision) throw Error(UNBESTAETIGT);
    if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
    const kopfRevision = Number(r.editRevision);
    const editRevision = Number.isSafeInteger(kopfRevision) ? kopfRevision
      : Number.isSafeInteger(r.daten?.editRevision) ? r.daten.editRevision : vorher.projekt.editRevision + 1;
    const projekt = {...vorher.projekt, editRevision, patterns:vorher.projekt.patterns.map(m => m.id === ziel.muster
      ? {...m, notes:notenTeilAnwenden(m.notes, {weg, setzen})} : m)};
    // Die Antwort nennt die Tiefe des Verlaufs mit denselben Feldern wie das Lesen der Bearbeitungssicht.
    const verlauf = r.daten && Number.isFinite(r.daten.rueckgaengig) ? {...vorher.verlauf, ...r.daten} : vorher.verlauf;
    zustand = {...vorher, projekt:mitWahl(projekt, vorher.name, vorher.adresse), revision:r.revision, editRevision, verlauf,
      nachladenNoetig:false, klangHinweise:klangHinweiseAus(r.daten)};
    konfliktEntwurf = null;
  }
  /**
   * Was die Engine anders rechnet als die Vorwegnahme (die Herkunft `geaendert` eines Presets), steht erst nach dem
   * nächsten Lesen im Stand. Ohne Vorwegnahme, mit begrenzten Werten oder einem eben angelegten Klang je Muster (die
   * Engine legt eine vollständige Kopie an) liest die Tat den Stand neu. Läuft nur innerhalb von `reihe`.
   */
  async function werteTat(rumpf, lokal) {
    if (typeof lokal !== 'function') return schreiben('bearbeitung', rumpf);
    const vorher = offen(), begonnen = epoche;
    const r = await antwort(projektAdresse(vorher.name, 'bearbeitung', vorher.revision), {
      method:'PUT', headers:{'Content-Type':'application/json'}, body:JSON.stringify(rumpf),
    });
    if (!r.revision) throw Error(UNBESTAETIGT);
    if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
    // Nennt die Engine die Änderung selbst, ist der Stand genau und nicht nur vorweggenommen: Das nächste ganze Dokument
    // muss dann nicht erst lesen (`frisch`).
    const genau = vorher.vorweg ? null : ausQuittung(vorher, r);
    if (genau) { zustand = genau; konfliktEntwurf = null; return; }
    let projekt = null;
    // Eine Vorwegnahme aus der Quittung rechnet mit dem, was die Engine geschrieben hat; sie sagt selbst `null`, wenn
    // etwas nicht passt. Ein angelegter Klang je Muster liest immer nach.
    if (lokal.ausAntwort === true) {
      if (r.daten && r.daten.eigenerKlangAngelegt !== true) { try { projekt = lokal(vorher.projekt, r.daten) ?? null; } catch { projekt = null; } }
    }
    else if (werteQuittiert(rumpf, r.daten)) { try { projekt = lokal(vorher.projekt) ?? null; } catch { projekt = null; } }
    if (!projekt) return nachSchreibenLesen(vorher, r);
    const kopfRevision = Number(r.editRevision);
    const editRevision = Number.isSafeInteger(kopfRevision) ? kopfRevision
      : Number.isSafeInteger(r.daten?.editRevision) ? r.daten.editRevision : vorher.projekt.editRevision + 1;
    const verlauf = r.daten && Number.isFinite(r.daten.rueckgaengig) ? {...vorher.verlauf, ...r.daten} : vorher.verlauf;
    zustand = {...vorher, projekt:mitWahl({...projekt, editRevision}, vorher.name, vorher.adresse), revision:r.revision,
      editRevision, verlauf, nachladenNoetig:false, vorweg:true, klangHinweise:klangHinweiseAus(r.daten)};
    konfliktEntwurf = null;
  }
  /**
   * Fahrten setzen und löschen: eine Bearbeitungstat mit den geänderten Bahnen, ohne den Stand danach zu lesen. Kennt
   * die Engine die Tat nicht (400), geht dieselbe Änderung als ganzes Dokument hinaus — ein Rückgängig-Schritt wie die
   * Tat —, und die Sitzung merkt es sich. Läuft nur innerhalb von `reihe`.
   */
  let ohneFahrtTat = false;
  async function fahrtTat(rumpf, lokal) {
    if (!ohneFahrtTat) {
      try { return await werteTat(rumpf, lokal); }
      catch (e) { if (e?.status !== 400) throw e; }
    }
    const vorher = await frisch(), begonnen = epoche, projekt = lokal(vorher.projekt);
    if (!projekt) throw Error('Das Muster dieser Fahrt gibt es nicht mehr.');
    const r = await antwort(projektAdresse(vorher.name, 'kanonisch', vorher.revision), {
      method:'PUT', headers:{'Content-Type':'application/json'}, body:projektRumpf(projekt),
    });
    if (!r.revision) throw Error(UNBESTAETIGT);
    if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
    ohneFahrtTat = true;
    const kopfRevision = Number(r.editRevision);
    const editRevision = Number.isSafeInteger(kopfRevision) ? kopfRevision
      : Number.isSafeInteger(r.daten?.editRevision) ? r.daten.editRevision : vorher.projekt.editRevision + 1;
    const verlauf = r.daten && Number.isFinite(r.daten.rueckgaengig) ? {...vorher.verlauf, ...r.daten} : vorher.verlauf;
    zustand = {...vorher, projekt:mitWahl({...projekt, editRevision}, vorher.name, vorher.adresse), revision:r.revision,
      editRevision, verlauf, nachladenNoetig:false, vorweg:true, klangHinweise:klangHinweiseAus(r.daten)};
    konfliktEntwurf = null;
  }
  /** Der nächste, der das ganze Dokument schreibt, liest es ebenso (`vorweg`). Läuft nur innerhalb von `reihe`. */
  async function dokumentTat(lokal) {
    const vorher = await frisch(), begonnen = epoche;
    const projekt = lokal(vorher.projekt);
    if (!projekt) throw Error('Die Änderung passt nicht mehr zum Projektstand.');
    const r = await antwort(projektAdresse(vorher.name, 'kanonisch', vorher.revision), {
      method:'PUT', headers:{'Content-Type':'application/json'}, body:projektRumpf(projekt),
    });
    if (!r.revision) throw Error(UNBESTAETIGT);
    if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
    const kopfRevision = Number(r.editRevision ?? NaN);
    const editRevision = r.editRevision !== null && Number.isSafeInteger(kopfRevision) ? kopfRevision
      : Number.isSafeInteger(r.daten?.editRevision) ? r.daten.editRevision : vorher.projekt.editRevision + 1;
    const verlauf = r.daten && Number.isFinite(r.daten.rueckgaengig) ? {...vorher.verlauf, ...r.daten} : vorher.verlauf;
    zustand = {...vorher, projekt:mitWahl({...projekt, editRevision}, vorher.name, vorher.adresse), revision:r.revision,
      editRevision, verlauf, nachladenNoetig:false, vorweg:true, klangHinweise:klangHinweiseAus(r.daten)};
    konfliktEntwurf = null;
  }
  /** Was nach einem bestätigten Schreiben ohne eigene Rechnung folgt: der Stand der Engine, gelesen. Bis das Lesen
   * zurück ist, gilt `nachladenNoetig` (dieselben Schritte wie `schreiben`). */
  async function nachSchreibenLesen(vorher, r) {
    const name = r.projekt || r.daten?.projekt || vorher.name;
    const varianteVon = r.daten?.varianteVon ?? vorher.varianteVon ?? null;
    const klangHinweise = klangHinweiseAus(r.daten);
    zustand = { ...vorher, name, varianteVon, revision: r.revision, verlauf: r.daten, nachladenNoetig: true,
      editRevision: r.daten?.editRevision ?? vorher.editRevision, klangHinweise };
    zustand = {...await lesen(name, vorher.adresse), varianteVon, klangHinweise};
    konfliktEntwurf = null;
  }
  /**
   * Was seit dem eigenen Stand geschah: Die Engine nennt es in der kleinen Bearbeitungssicht, und daraus wird der neue
   * Stand, ohne das ganze Projekt zu lesen. `null`, wenn sie es nicht nennt oder etwas nicht genau passt. Er gilt als
   * vorweggenommen.
   */
  async function seither(vorher) {
    if (!Number.isSafeInteger(vorher.projekt.editRevision)) return null;
    const seit = new URLSearchParams({seit:vorher.projekt.editRevision, stand:vorher.revision});
    return ausQuittung({...vorher, vorweg:true}, await antwort(`${projektAdresse(vorher.name, 'bearbeitung')}&${seit}`));
  }
  /** Den geltenden Stand der Platte lesen; nur innerhalb der Auftragsreihe. */
  async function nachLesen() {
    const vorher = offen(), begonnen = epoche;
    const gelesen = await seither(vorher) ?? await lesen(vorher.name, vorher.adresse);
    if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
    zustand = {...gelesen, varianteVon:vorher.varianteVon ?? null};
    return zustand;
  }
  /**
   * Zurück und Vor nach einem fremden Schreiben: Eine veraltete Revision heißt nur, dass jemand anders geschrieben hat;
   * der eigene Schritt liegt unberührt in der Engine (`server/projekte/verlauf.rs` prüft sie vor dem Griff). Also einmal
   * lesen und wiederholen, wie der Schreibweg. Hat der andere genau das verändert, was der Schritt zurücknähme
   * (`objectChanged`, geprüft noch vor der Revision), hat die Engine ihn verworfen und nichts geschrieben: Dann wird
   * gelesen und ihr Satz gesagt, nie wiederholt (das nähme einen älteren Schritt zurück), und das Studio bleibt frei.
   */
  async function verlaufSchritt(rumpf, beiNeuemStand, nachgelesen) {
    try { return await verlaufSchreiben(rumpf, beiNeuemStand); }
    catch (e) {
      if (!e?.konflikt) throw e;
      const s = await nachLesen();
      if (typeof nachgelesen === 'function') nachgelesen(s.projekt);
      if (e.daten?.code === 'objectChanged') throw new SeqProjektFehler(e.daten.message || e.message, e.status, e.daten);
      return verlaufSchreiben(rumpf, beiNeuemStand);
    }
  }
  /**
   * Zurück und Vor: Was sich geändert hat, steht in der Quittung (`ausQuittung`); passt sie nicht, wird der Stand gelesen.
   * Scheitert das Lesen, gilt `nachladenNoetig` mit der quittierten Revision. Läuft nur innerhalb von `reihe`.
   */
  async function verlaufSchreiben(body, beiNeuemStand) {
    const vorher = offen(), begonnen = epoche;
    const r = await antwort(projektAdresse(vorher.name, 'bearbeitung', vorher.revision), {
      method: 'PUT', headers: {'Content-Type':'application/json'}, body: JSON.stringify(body),
    });
    if (!r.revision) throw Error(UNBESTAETIGT);
    if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
    const name = r.projekt || r.daten?.projekt || vorher.name;
    const varianteVon = r.daten?.varianteVon ?? vorher.varianteVon ?? null;
    const klangHinweise = klangHinweiseAus(r.daten);
    // Was sich geändert hat, steht in der Quittung: Der neue Stand ist gerechnet, nicht gelesen. Ein vorweggenommener
    // Stand bleibt einer (`vorweg`).
    const gerechnet = ausQuittung(vorher, r);
    if (gerechnet) {
      zustand = gerechnet;
      konfliktEntwurf = null;
      if (typeof beiNeuemStand === 'function') {
        try { beiNeuemStand({vorher: vorher.revision, nachher: r.revision}); } catch { /* Ein Zuhörer hält den Auftrag nicht auf. */ }
      }
      return zustand;
    }
    let gelesen;
    try {
      gelesen = await lesen(name, vorher.adresse);
      if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
    } catch (e) {
      zustand = { ...vorher, name, varianteVon, revision: r.revision, verlauf: r.daten, nachladenNoetig: true,
        editRevision: r.daten?.editRevision ?? vorher.editRevision, klangHinweise };
      konfliktEntwurf = null;
      throw e;
    }
    zustand = {...gelesen, varianteVon, klangHinweise};
    konfliktEntwurf = null;
    if (typeof beiNeuemStand === 'function') {
      try { beiNeuemStand({vorher: vorher.revision, nachher: zustand.revision}); } catch { /* Ein Zuhörer hält den Auftrag nicht auf. */ }
    }
    return zustand;
  }
  /** Vor jedem Schreiben oder Kopieren des ganzen Dokuments: Ein Stand mit vorweggenommenen Werten (`werteTat`) wird
   * erst gelesen. Läuft nur innerhalb von `reihe`. */
  async function frisch() {
    const s = offen();
    if (!s.vorweg) return s;
    const begonnen = epoche, gelesen = await lesen(s.name, s.adresse);
    if (begonnen !== epoche) throw Error('Verbindung erneuert. Schreibstand vor einem weiteren Griff prüfen.');
    zustand = {...gelesen, varianteVon:s.varianteVon ?? null, klangHinweise:s.klangHinweise};
    return zustand;
  }
  async function zusammenSchreiben(basis, entwurf, auswahl = {}, gesehen = null) {
    const begonnen=epoche, aktuell=await lesen(offen().name,offen().adresse);
    if(begonnen!==epoche)throw Error('Verbindung erneuert. Entwurf erhalten.');
    // Die Schemaversion folgt aus dem Inhalt und ist keine Identität: Legt ein anderer
    // Schreiber die 33. Spur an, wird sie 4.
    if(['id','schema','ppq'].some(key=>basis[key]!==aktuell.projekt[key]||entwurf[key]!==basis[key])) {
      throw new SeqProjektFehler('Projektidentität oder Zeitbasis wurde geändert. Eigenen Entwurf erhalten; Projekt neu laden.',409,{revision:aktuell.revision},true);
    }
    // Eine Entscheidung gilt nur für die gezeigte Fassung. Neue Änderungen
    // werden erneut erklärt, niemals mit einer alten Zustimmung überschrieben.
    const result=seqFelderZusammenfuehren(basis,entwurf,aktuell.projekt,
      gesehen===aktuell.revision?auswahl:{});
    if(result.offen.length) {
      konfliktSchluessel=`${aktuell.revision}|${result.konflikte.map(k=>k.pfad).join('|')}`;
      konfliktEntwurf={basis:kopie(basis),entwurf:kopie(entwurf),revision:aktuell.revision,konflikte:result.konflikte};
      throw new SeqProjektFehler(`Feldkonflikt: ${result.offen.map(c=>c.pfad).join(', ')}. Werte vergleichen und je Feld wählen.`,
        409,{revision:aktuell.revision,felder:result.konflikte},true);
    }
    return schreiben('kanonisch',result.projekt,aktuell.revision);
  }
  async function mitFeldvergleich(format,body) {
    // Die Basis als Verweis, nicht als Kopie: `zustand` wird bei jedem Schreiben und
    // Lesen ersetzt, nie verändert.
    const basis=offen().projekt;
    try{return await schreiben(format,body);}
    catch(e){
      if(!e.konflikt)throw e;
      const entwurf=kopie(basis);
      if(format==='kanonisch')Object.assign(entwurf,body);
      else entwurf.patterns.find(p=>p.id===body.ziel.muster).notes=kopie(body.noten);
      return zusammenSchreiben(kopie(basis),entwurf);
    }
  }
  return {
    verbindungReset() { epoche++; },
    /**
     * Trägt die Datei noch die Revision dieses Stands? Kein Quellenwechsel: Renderer und lokale Entwürfe behalten ihre
     * Basis. Gelesen wird nur die kleine Bearbeitungssicht, sie nennt dieselbe Revision im Kopf.
     */
    pruefeWiederverbindung({klang = false} = {}) {
      return nacheinander(async () => {
        const vorher = offen(), begonnen = epoche;
        const revision = (await antwort(projektAdresse(vorher.name, 'bearbeitung'))).revision
          ?? (await lesen(vorher.name, vorher.adresse)).revision;
        // Ein Spiegel, den die Engine gerade nicht bauen kann, hält die Wiederverbindung nicht auf.
        const traeger = klang ? await spiegel(vorher.name, vorher.adresse).catch(() => null) : null;
        if (begonnen !== epoche) throw Error('Verbindung während der Kontextprüfung erneut unterbrochen.');
        return {gleich:revision === vorher.revision, revision, ...(klang ? {klangFehlt:traeger?.klangHerkunft === null} : {})};
      });
    },
    versionSichern(name) {
      return nacheinander(async () => {
        const s = await frisch(), begonnen = epoche;
        const kontext = (await antwort(adresse('/seq-kontext', {projekt:s.name,seqDeck:s.adresse,mitSnapshot:'true'}))).daten;
        const p = seqVersionDokument(s, kontext, name, {tafel: tafel()});
        if (begonnen !== epoche) throw Error('Verbindung erneuert. Version wurde nicht geschrieben.');
        const r = await antwort(projektAdresse(name, 'kanonisch', 'neu'), {
          method:'PUT',headers:{'Content-Type':'application/json'},body:projektRumpf(p),
        });
        if (!r.revision) throw Error('Keine Bestätigung für die Version. Projektliste prüfen.');
        return {name,revision:r.revision,herkunft:p.extensions.seqVersion};
      });
    },
    /** Exakte Variante des bestätigten Editorstands, ohne Quellen- oder Livewechsel. */
    objektVarianteSichern(name, objekt) {
      return nacheinander(async () => {
        const s=await frisch(), begonnen=epoche;
        if (s.name!==objekt.quelle.projekt || s.revision!==objekt.quelle.revision) throw Error('Die Objektquelle hat gewechselt. Erneut wählen.');
        const p=kopie(s.projekt); p.name=name;
        p.extensions??={};
        p.extensions.variantOf={project:s.name,revision:s.revision};
        p.extensions.objektUrsprung=kopie(objekt);
        delete p.extensions.favoriteProtection;
        if (begonnen!==epoche) throw Error('Verbindung erneuert. Keine Variante geschrieben.');
        const r=await antwort(projektAdresse(name,'kanonisch','neu'),{
          method:'PUT',headers:{'Content-Type':'application/json'},body:projektRumpf(p),
        });
        if (!r.revision || begonnen!==epoche) throw Error('Variante nicht abschließend bestätigt. Projektliste prüfen; nicht erneut senden.');
        return {name,revision:r.revision};
      });
    },
    stand: liefere,
    /** `true`: Der Stand ist neu. */
    async verlaufListe() {
      const s = zustand, begonnen = epoche;
      if (!s?.verlauf?.listeAlt) return false;
      const r = await antwort(projektAdresse(s.name, 'bearbeitung'));
      if (begonnen !== epoche || zustand?.name !== s.name || zustand.revision !== r.revision) return false;
      zustand = {...zustand, verlauf:r.daten};
      return true;
    },
    /** Der bestätigte Stand ohne Kopie, nur zum Lesen (Schreibweg, Quelle je Bild). Er wird nie verändert, nur ersetzt. */
    roh: () => zustand,
    /** Die eine Auftragsreihe des Projekts für den Schreibweg. */
    reihe: arbeit => nacheinander(arbeit),
    auftraege: () => eingereiht,
    notenTeilSenden: auftrag => notenTeil(auftrag),
    /** Innerhalb von `reihe`: eine beliebige Bearbeitungstat; liest danach den Stand wie `bearbeite`. */
    // Klang je Muster an, aus, übernehmen: Den Stand danach rechnet der Client nicht selbst, er liest ihn — aber ohne
    // Sperre, wie nach Zurück und Vor (`verlaufSchreiben`).
    tatInReihe: rumpf => rumpf?.tat === 'musterKlang' ? verlaufSchreiben(kopie(rumpf), null) : schreiben('bearbeitung', kopie(rumpf)),
    /** Innerhalb von `reihe`: eine reine Werte-Tat mit ihrer Vorwegnahme `lokal`, ohne Neulesen (`werteTat`). */
    werteTatInReihe: (rumpf, lokal) => werteTat(kopie(rumpf), lokal),
    /** Innerhalb von `reihe`: Fahrten setzen und löschen (`fahrtTat`). */
    fahrtTatInReihe: (rumpf, lokal) => fahrtTat(kopie(rumpf), lokal),
    /** Innerhalb von `reihe`: eine Änderung am ganzen Dokument, ohne Sperre (`dokumentTat`). */
    dokumentInReihe: lokal => dokumentTat(lokal),
    /** Innerhalb von `reihe`: den kanonischen Stand neu lesen (nach 409 oder fremdem Schreiben). */
    nachLesen,
    /** Die Notenquelle aus einem Arbeitsstand (Schreibweg), ohne das Projekt zu kopieren. */
    quelleAus(projekt, platz, trackId = null) { return seqQuelle({...offen(), projekt}, platz, trackId, idBasis); },
    freeze(platz, aktion, trackId = null) {
      return nacheinander(async () => {
        const s = offen(), muster = seqBesitzer(s.projekt, s.adresse).muster[platz];
        if (!muster || !['einfrieren', 'auftauen'].includes(aktion)) throw Error('Freeze-Auswahl fehlt.');
        const begun = epoche;
        const r = await antwort(adresse('/seq-freeze', {projekt:s.name, erwartet:s.revision,
          muster:muster.id, aktion, ...(trackId ? {spur:trackId} : {})}), {method:'PUT'});
        if (begun !== epoche || r.daten?.revision !== s.revision) throw Error('Freeze-Quelle geändert; Projekt erneut laden.');
        // Bestätigung und Favoritenschutz bleiben beim gemeinsamen CAS-PUT.
        return schreiben('kanonisch', r.daten.projekt);
      });
    },
    konflikt() { return konfliktEntwurf?kopie({revision:konfliktEntwurf.revision,konflikte:konfliktEntwurf.konflikte}):null; },
    /** Billige Frage je Bild: welcher Konflikt offen ist, ohne ihn zu kopieren. */
    konfliktKennung() { return konfliktEntwurf?konfliktSchluessel:null; },
    konfliktLoesen(auswahl) {
      return nacheinander(()=>{
        if(!konfliktEntwurf)throw Error('Kein offener Feldkonflikt.');
        const {basis,entwurf,revision}=konfliktEntwurf;
        return zusammenSchreiben(basis,entwurf,auswahl,revision);
      });
    },
    /** Der Satz zum letzten Griff, wenn er sich nicht zurücknehmen lässt; sonst `null`. */
    verlaufVerlust: () => (verlust && verlust.name === zustand?.name ? verlust.satz : null),
    aeltererStand: () => (aelter && aelter.name === zustand?.name ? {unberuehrt: aelter.revision === zustand.revision} : null),
    aeltererGesehen() { aelterBekannt = aelter?.revision ?? aelterBekannt; aelter = null; },
    standInfo() {
      if (!zustand) return null;
      const {name,adresse,revision,nachladenNoetig,editRevision,varianteVon}=zustand;
      return {name,adresse,revision,nachladenNoetig,editRevision,varianteVon};
    },
    quelle(platz, trackId = null) { return seqQuelle(offen(), platz, trackId, idBasis); },
    oeffnen(name, seq = 'global', quellziel = null) {
      seq = seqAdresse(seq);
      return nacheinander(async () => {
        await wahlVorWechsel(name, seq);
        const gelesen=await lesen(name, seq);
        if (quellziel) seqQuellbereichPruefen(gelesen,quellziel);
        zustand = gelesen; konfliktEntwurf=null; verlust=null; return liefere();
      });
    },
    /** `formen` macht aus dem Stand auf der Platte ein neues Stück; ohne es ist die Kopie gleich dem Original. */
    neu(name, seq = 'global', snapshot = null, vorlage = 'snapshot', formen = null) {
      seq = seqAdresse(seq);
      return nacheinander(async () => {
        await wahlVorWechsel(name, seq);
        // Eine Kopie des offenen Projekts trägt dessen Stand auf der Platte, nicht die Vorwegnahme (`werteTat`). Ein
        // früherer Stand trägt dieselbe Kennung und ist gerade nicht der von jetzt.
        if (snapshot && vorlage !== 'stand' && zustand?.vorweg && snapshot.id === zustand.projekt?.id) snapshot = (await frisch()).projekt;
        // Eine Kopie ist gleich dem Original. Bereinigt wird nur, was aus dem Spiegel der Engine kommt.
        const projekt = snapshot ? (formen ?? kopie)(snapshot) : seqGeraeteKlangBereinigen(await spiegel(name, seq, vorlage), tafel());
        // Die Herkunft beschreibt den Spiegel, nicht das Projekt: Sie gehört nicht in die Datei.
        delete projekt.klangHerkunft;
        // Der Arbeitsplatz spielt den gewählten Musterplatz. Die frühere
        // Kette bleibt im Dokument, greift hier aber nicht unbemerkt vor.
        if (!snapshot) seqBesitzer(projekt, seq).zustand.chainEnabled = false;
        projekt.name = name;
        if (snapshot) {
          // Ein eigenes Stück ist kein Startprojekt mehr: Mit der Marke gälte es als unberührtes Original.
          delete projekt.extensions?.startprojekt;
          // Ein neues Stück mit demselben Klang ist keine Variante des alten.
          if (!formen) seqFamilienKopie(projekt,zustand ?? {projekt:snapshot,name:snapshot.name,revision:null});
          projekt.id = `sequenzer:${crypto.randomUUID()}`; projekt.editRevision = 0;
        }
        const r = await antwort(projektAdresse(name, 'kanonisch', 'neu'), {
          method: 'PUT', headers: {'Content-Type':'application/json'}, body: projektRumpf(projekt),
        });
        if (!r.revision) throw Error('Das neue Projekt wurde nicht bestätigt.');
        // Auch eine Neuanlage kann nach der Schreibquittung beim Lesen
        // scheitern. Die bestätigte Datei bleibt dann gezielt nachladbar.
        zustand = {name,adresse:seq,projekt,revision:r.revision,nachladenNoetig:true,
          editRevision:r.daten?.editRevision??projekt.editRevision,verlauf:r.daten};
        zustand = {...await lesen(name, seq), klangHinweise: klangHinweiseAus(r.daten)};
        return liefere();
      });
    },
    speichereNoten(platz, rolle) {
      // Die Rolle wird beim Aufruf eingefroren, nicht erst nach einer früheren
      // HTTP-Antwort. Ein weiterer Zeigergriff verändert diesen Auftrag nicht.
      const notenstand = kopie(rolle);
      return nacheinander(() => mitFeldvergleich('bearbeitung', seqNotenWunsch(offen(), platz, notenstand)));
    },
    bearbeite(wunsch) {
      const body = kopie(wunsch);
      return nacheinander(() => schreiben('bearbeitung', body));
    },
    /** `ohneNoten`: Der Griff fasst keine Note an (Effektregler loslassen); er bekommt die Notenlisten nur zum Lesen. */
    aendere(mutator, {ohneNoten = false} = {}) {
      return nacheinander(async () => {
        // Das ganze Dokument geht hinaus: erst der Stand der Platte, falls Werte nur vorweggenommen sind (`werteTat`).
        await frisch();
        const p = (ohneNoten ? kopieOhneNoten : kopie)(offen().projekt);
        const ergebnis = mutator(p, seqBesitzer(p, offen().adresse)) ?? p;
        seqBesitzer(ergebnis, offen().adresse);
        return mitFeldvergleich('kanonisch', ergebnis);
      });
    },
    /** `nurAn` wird erst gefragt, wenn der Abzug da ist. */
    klangUebernehmen(nurSamples = null, {aufProbe = [], nurAn = () => false} = {}) {
      return nacheinander(async () => {
        const s = await frisch(), live = await spiegel(s.name, s.adresse);
        // Nur Klang aus diesem Projekt wird übernommen. Die Slices aus dem Schnitt prüft ihr eigener Merker.
        if (!nurSamples) seqKlangHerkunftPruefen(live, s);
        return mitFeldvergleich('kanonisch', mergeSeqKlangSnapshot(s.projekt, live, s.adresse, nurSamples, {tafel: tafel(), aufProbe, nurAn: !nurSamples && nurAn()}));
      });
    },
    /**
     * Ein Schritt zurück oder vor, ohne Sperre während des Lesens (`verlaufSchreiben`); gibt den Stand ohne Kopie. Ebenso
     * der Sprung zu einem eben gehörten Moment.
     */
    verlauf(tat, {beiNeuemStand = null, nachgelesen = null} = {}) {
      const rumpf = typeof tat === 'string' ? {tat} : tat;
      if (!['rueckgaengig', 'wiederholen', 'standHolen'].includes(rumpf.tat)) throw Error('Unbekannte Verlaufsrichtung.');
      return nacheinander(() => verlaufSchritt(rumpf, beiNeuemStand, nachgelesen));
    },
    /** Die Musterwahl, sofort und ohne Auftrag. In die Datei bringt sie `musterWahlSichern`. */
    musterWahl({gewaehlt = null, spielt = null, kette = null}) {
      const s = offen(), alt = wahlOffen?.name === s.name && wahlOffen.adresse === s.adresse ? wahlOffen : null;
      const w = {name:s.name, adresse:s.adresse, gewaehlt:gewaehlt ?? alt?.gewaehlt ?? null,
        spielt:spielt ?? alt?.spielt ?? null, kette:kette ?? alt?.kette ?? null};
      const projekt = seqMitMusterWahl(s.projekt, s.adresse, w);
      if (!projekt) throw Error('Dieser Musterplatz fehlt.');
      wahlOffen = w;
      zustand = {...zustand, projekt};
    },
    /** Was davon klingen soll und noch nicht in der Datei steht: Felder für `seqZeitlinieAktivieren`, sonst leer. */
    musterWahlOffen(name) {
      const w = wahlOffen;
      if (!w || w.name !== name) return {};
      return {...(w.spielt === null ? {} : {muster:w.spielt}), ...(w.kette === null ? {} : {kette:w.kette})};
    },
    musterWahlSichern({beiNeuemStand = null} = {}) { return nacheinander(() => wahlSchreiben(beiNeuemStand)); },
    aktiviere() {
      return nacheinander(async () => {
        const s = offen();
        if (!aktivieren) throw Error('Die Live-Verbindung fehlt.');
        return aktivieren({projekt:s.name, seqDeck:s.adresse === 'global' ? null : s.adresse});
      });
    },
  };
}
