/**
 * Das Tempo eines Musters. Ein Sequenzer hat sein Grundtempo (`tempoBpm` in seinem Zustand); ein Muster darf ein eigenes tragen
 * (`tempoBpm` am Muster). Welche Zahl gilt, sagt in der Oberfläche nur diese Datei, in der Engine `projekt/mustertempo.rs`.
 */

const GRENZEN = Object.freeze([40, 220]);

/** Der Zustand eines Sequenzers im Dokument, sonst null. `besitzer`: `global` oder der Buchstabe eines Decks. */
export const zustandVon = (projekt, besitzer = 'global') => !besitzer || besitzer === 'global' ? projekt?.globalSequencer?.state ?? null
  : projekt?.decks?.find(d => d?.address === String(besitzer).toLowerCase().charCodeAt(0) - 97)?.sequencer ?? null;
const musterVon = (projekt, id) => projekt?.patterns?.find(m => m?.id === id) ?? null;

/** Das eigene Tempo dieses Musters, sonst null. */
export const eigenesTempo = muster => Number.isFinite(muster?.tempoBpm) ? muster.tempoBpm : null;
/** Trägt an diesem Sequenzer irgendein Muster ein eigenes? */
export function traegtTempi(projekt, besitzer = 'global') {
  const ids = zustandVon(projekt, besitzer)?.patternIds ?? [];
  return !!projekt?.patterns?.some(m => eigenesTempo(m) !== null && ids.includes(m.id));
}

/** Das Tempo, in dem das Muster `id` an diesem Sequenzer spielt; ohne `id` das gezeigte. */
export function bpmVon(projekt, besitzer = 'global', id = null) {
  const z = zustandVon(projekt, besitzer), bpm = Number(eigenesTempo(musterVon(projekt, id ?? z?.selectedPatternId)) ?? z?.tempoBpm);
  return bpm > 0 ? bpm : 120;
}

/** Das Tempo dessen, was dieser Sequenzer spielt: das der Kette, wenn sie an ist, sonst das des spielenden Musters. */
export function folgeBpm(projekt, besitzer = 'global') {
  const z = zustandVon(projekt, besitzer), glied = z?.chainEnabled ? z.chain?.find(g => g.repeats !== 0) : null;
  return bpmVon(projekt, besitzer, glied?.patternId ?? z?.playingPatternId);
}

/** Das Tempo, bei dem diese Teile zusammen so lange dauern, wie sie dauern: `[{muster, takte}]`, je Teil im Tempo seines Musters. */
export function bpmDerTeile(projekt, besitzer, teile) {
  let takte = 0, zeit = 0;
  for (const t of teile) { takte += t.takte; zeit += t.takte / bpmVon(projekt, besitzer, t.muster); }
  return zeit > 0 ? takte / zeit : bpmVon(projekt, besitzer);
}

/** Eine BPM-Zahl, wie man sie liest: `159,4`. */
export const tempoText = bpm => String(bpm).replace('.', ',');

/** Warum diese Kette nicht spielen kann, mit den Worten der Engine; sonst null. Aus darf sie so stehen bleiben. `bpmJe` nennt das
 * Tempo je Muster, wenn es noch nicht im Dokument steht. */
export function kettenTempoSatz(projekt, besitzer, chain, bpmJe = id => bpmVon(projekt, besitzer, id)) {
  const tempi = [...new Set((chain ?? []).filter(g => g.repeats !== 0).map(g => bpmJe(g.patternId)))];
  if (tempi.length < 2) return null;
  return `Eine Kette spielt in einem Tempo, hier stehen Muster mit ${tempoText(tempi[0])} und ${tempoText(tempi[1])} BPM: die Kette ausschalten oder den Mustern dasselbe Tempo geben`;
}

/** Wem eine Tempoeingabe gilt, solange dieses Muster gezeigt ist: seiner Kennung, wenn es ein eigenes trägt, sonst `null`, dem
 * Grundtempo. */
export const tempoZiel = (projekt, id) => eigenesTempo(musterVon(projekt, id)) === null ? null : id;

/** Warum diese Tempoeingabe nicht geht: Danach spielte die eingeschaltete Kette in zwei Tempi. Sonst null. */
export function eingabeSatz(projekt, besitzer, {bpm, muster = null}) {
  const z = zustandVon(projekt, besitzer);
  return z?.chainEnabled ? kettenTempoSatz(projekt, besitzer, z.chain, id => tempoZiel(projekt, id) === muster ? bpm : bpmVon(projekt, besitzer, id)) : null;
}

/** Stellt im Entwurf `projekt` ein Tempo: `muster` nennt sein Ziel (`tempoZiel`). */
export function tempoStellen(projekt, besitzer, {bpm, muster = null}) {
  const ziel = muster === null ? zustandVon(projekt, besitzer) : musterVon(projekt, muster);
  if (ziel && (muster === null || eigenesTempo(ziel) !== null)) ziel.tempoBpm = bpm;
}

/** `projekt` mit eigenem Tempo für dieses Muster (`an`: es behält das, in dem es eben spielt) oder ohne: Dann gilt wieder das
 * Grundtempo. Alles andere bleibt dasselbe Objekt, das übergebene Projekt auch. Eine Absage kommt als Satz. */
export function mitEigenemTempo(projekt, besitzer, id, an) {
  const muster = musterVon(projekt, id), z = zustandVon(projekt, besitzer);
  if (!muster || !z?.patternIds?.includes(id)) throw Error('Das Muster gehört nicht mehr zu diesem Sequenzer.');
  if (an === (eigenesTempo(muster) !== null)) return projekt;
  const {tempoBpm: _weg, ...ohne} = muster, neu = an ? {...muster, tempoBpm: bpmVon(projekt, besitzer, id)} : ohne;
  const p = {...projekt, patterns: projekt.patterns.map(m => m === muster ? neu : m)};
  const satz = z.chainEnabled ? kettenTempoSatz(p, besitzer, z.chain) : null;
  if (satz) throw Error(satz);
  return p;
}

/** Taugt diese Zahl als Tempo? Derselbe Bereich wie in der Engine. */
export const tempoGilt = bpm => Number.isFinite(bpm) && bpm >= GRENZEN[0] && bpm <= GRENZEN[1];
