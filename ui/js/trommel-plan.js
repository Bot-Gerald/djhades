// Die Modulpläne der Trommelstimmen: je Klangart, welche Reglergruppen sie hat und welches Bild jede zeigt.
//
// Alle Stimmen stehen in derselben Ordnung: links der ganze Schlag, dann von innen nach außen, was ihn formt (Ton, Anschlag,
// Druck, Klang, Raum), rechts immer der Ausgang der Stimme und das ganze Kit.
import { FAHRTKNOEPFE, LINIE, stiftStellt } from './kick-stift.js';
import { ZEICHNEN } from './tonkurve.js';

/** Feste Breiten von Schlag, Ausgang und Kit. */
const BREITE = Object.freeze({ schlag: '26%', rand: '124px', blick: '148px' });

const tonfahrt = (name, regler, schalter) => ({ kennung: 'ton', name, symbol: 'kurve', bild: 'tonfahrt', regler, ...(schalter ? { schalter } : {}) });
const anschlag = (menge, zweit) => ({ kennung: 'anschlag', name: 'Anschlag\u2060', symbol: 'anschlag', bild: 'anschlagzeit', regler: zweit ? [menge, zweit] : [menge], r: { menge, zweit } });
const druck = (id, form, art) => ({ kennung: 'druck', name: 'Druck', symbol: 'drive', bild: 'druck', regler: form ? [form, id] : [id], ...(art ? { schalter: art } : {}), r: { druck: id, form, art } });
const klang = (regler = [], r = {}) => ({ kennung: 'klang', name: 'Klang', symbol: 'spektrum', bild: 'schlagklang', regler, nurBild: true, r });
const blech = { kennung: 'blech', name: 'Blech\u2060', symbol: 'raster', bild: 'blech', regler: ['metal.grit'], schalter: 'metal.table', r: { raster: 'metal.grit', tafel: 'metal.table' } };
const tafelMetall = { schlag: ['metal.holdMs', 'drum.decayT60Seconds'], mitte: [blech, klang(['metal.highpassHz'])] };
const einTon = { schlag: ['drum.decayScale'], mitte: [tonfahrt('Töne', ['drum.tuneSemitones']), klang()] };

/** Die gezeichnete Tonfahrt der Kick: Punkte und Bögen stellt nur die Hand im Bild; der Stift legt sie auf die Fahrt. */
const gezeichnet = { still: LINIE, mitStufe: (id, w, wert, param, wo) => (id === ZEICHNEN ? stiftStellt(w >= 0.5, wert, param, wo) : null),
  ruht: { 'vcokick.snapMs': (wert) => (wert(ZEICHNEN) >= 0.5 && wert('vcokick.snapMs') <= wert('vcokick.sweepMs') ? 'Die gezeichnete Linie führt.' : '') } };

/** Klangart → Regler am ganzen Schlag und die Module der Mitte. */
const STIMMEN = Object.freeze({
  drumkick: { schlag: ['drum.decayT60Seconds'], mitte: [
    tonfahrt('Tonfahrt', ['kick.tuneHz', 'kick.attackSemitones', 'kick.sagSemitones']), anschlag('kick.clickAmount', 'kick.secondPulse'),
    druck('kick.drive'), klang(['kick.colorHz'])] },
  vcokick: { ...gezeichnet, schlag: ['vcokick.holdMs', 'drum.decayT60Seconds'], mitte: [
    tonfahrt('Tonfahrt', FAHRTKNOEPFE, [ZEICHNEN, 'vcokick.followNote']),
    anschlag('vcokick.attackAmount', 'vcokick.attackHz'), { ...druck('vcokick.driveDb', 'vcokick.shape', 'vcokick.driveMode'), breit: 1.25 }, klang(['vcokick.highpassHz', 'vcokick.colorHz'])] },
  kickrumble: { schlag: ['rumble.offsetSeconds', 'rumble.lengthT60Seconds'], mitte: [
    { kennung: 'pumpen', name: 'Pumpen', symbol: 'pumpen', bild: 'pumpen', regler: ['rumble.duckAmount', 'rumble.returnSeconds'], r: { tiefe: 'rumble.duckAmount', rueck: 'rumble.returnSeconds' } },
    druck('rumble.driveDb'), klang(['rumble.tuneHz', 'rumble.lowpassHz'])] },
  drumsnare: { schlag: ['snare.bodyDecayScale', 'snare.wireDecayScale'], mitte: [
    tonfahrt('Fell', ['drum.tuneSemitones', 'snare.tone', 'snare.bodyLevel']), klang(['snare.snappy', 'snare.bodyHighpassHz'])] },
  vcosnare: { schlag: ['vcosnare.bodyDecayScale', 'vcosnare.wireDecayScale'], mitte: [
    tonfahrt('Fell', ['drum.tuneSemitones', 'vcosnare.bendSemitones']), klang(['vcosnare.snappy', 'vcosnare.tone']), druck('vcosnare.driveDb')] },
  drumtom: { schlag: ['drum.decayScale'], mitte: [tonfahrt('Tonfahrt', ['tom.tuneHz']), klang()] },
  vcotom: { schlag: ['drum.decayScale'], mitte: [
    tonfahrt('Tonfahrt', ['vcotom.tuneHz', 'vcotom.sweepSemitones']), anschlag('vcotom.attackAmount'), druck('vcotom.driveDb'), klang()] },
  drumrim: einTon,
  drumbell: einTon,
  threerim: { schlag: ['drum.decayScale'], mitte: [tonfahrt('Töne', ['drum.tuneSemitones']), druck('threerim.driveDb'), klang()] },
  drumclap: { schlag: ['clap.spread', 'clap.tailT60Seconds'], mitte: [klang()] },
  roomclap: { schlag: ['roomclap.spread', 'roomclap.tailT60Seconds'], mitte: [
    klang(['drum.tuneSemitones', 'roomclap.toneHz', 'roomclap.bite'], { senkrecht: { 'roomclap.toneHz': 'roomclap.bite' } }), druck('roomclap.driveDb'),
    { kennung: 'raum', name: 'Raum', symbol: 'raum', bild: 'kammer', regler: ['roomclap.roomAmount', 'roomclap.roomT60Seconds', 'roomclap.roomPredelayMs', 'roomclap.roomDampHz', 'roomclap.roomHighpassHz'],
      r: { menge: 'roomclap.roomAmount', zeit: 'roomclap.roomT60Seconds', vor: 'roomclap.roomPredelayMs', daempf: 'roomclap.roomDampHz', tief: 'roomclap.roomHighpassHz' } }] },
  drumcymbal: { schlag: ['drum.decayScale'], mitte: [klang(['cymbal.tone'])] },
  drumhat: { schlag: ['hat.decayT60Seconds'], mitte: [klang()] },
  tablehat: tafelMetall,
  tablecymbal: tafelMetall,
  bankpoly: { schlag: ['pitch.transposeSemitones', 'amp.decaySeconds'], rand: ['sample.width'], mitte: [
    klang(['filter.lowCutHz', 'filter.baseHz', 'filter.resonance', 'sample.warmth', 'sample.bite'], { rad: 'filter.resonance', senkrecht: { 'filter.baseHz': 'filter.resonance' } }),
    { kennung: 'staerke', name: 'Dynamik', symbol: 'akzent', bild: 'staerken', schalter: 'sample.choke', regler: ['sample.dynamics', 'sample.velocity', 'sample.velocityColor'],
      r: { anschlag: 'sample.velocity', faerbt: 'sample.velocityColor', daempft: 'sample.choke' } }] },
});
/** Die Gruppe steht darüber; am Knopf reicht, was er in ihr tut. */
const NAMEN = Object.freeze({
  'vcokick.sweepMs': 'Dauer', 'vcokick.snapMs': 'Schnalzzeit', 'vcokick.attackAmount': 'Stärke', 'vcokick.attackHz': 'Ton', 'vcotom.attackAmount': 'Stärke', 'vcotom.sweepSemitones': 'Tiefe',
  'roomclap.roomAmount': 'Menge',
  'pitch.transposeSemitones': 'Stimmung', 'amp.decaySeconds': 'Abklingen', 'sample.velocityColor': 'Härte',
});
const STUFEN = Object.freeze({ soft: ['kennweich'], hard: ['kennhart'], asym: ['kennasym'], closed: ['hatzu'], open: ['hatoffen'], crash: ['beckencrash'], ride: ['beckenride'] });
const STUFEN_JE = Object.freeze({ [ZEICHNEN]: { off: ['abklingen'], on: ['stift'] }, 'vcokick.followNote': { off: ['schloss'], on: ['noten'] }, 'sample.choke': { off: ['abklingen'], on: ['stumm'] } });

/** Die Bilder der Kit-Regler: was sie heißen, je Regler. */
const KITROLLE = Object.freeze({ 'drum.accentAmount': 'akzent', 'sample.dynamics': 'staerke', 'pitch.transposeSemitones': 'lage' });

/**
 * Der Plan einer Stimme für `baueInstrument`.
 * @param {{ rolle: string, anzeigename: string, klangart: string }} rolle
 * @param {object[]} tafel die Regler ihrer Klangart
 * @param {{ param: string, rollen: 'alle' | string[] }[]} kit die Regler des ganzen Geräts, wie der Katalog sie nennt. Was alle Stimmen
 * angeht, steht im Modul „Kit“; was nur einige angeht (das Metall der Becken und Hats), steht bei ihnen unter „Klang“.
 */
export function trommelPlan(rolle, tafel, kit) {
  const s = STIMMEN[rolle.klangart] ?? { schlag: [], mitte: [] };
  const alle = kit.filter((k) => k.rollen === 'alle').map((k) => k.param);
  const eigen = kit.filter((k) => k.rollen !== 'alle' && k.rollen.includes(rolle.rolle)).map((k) => `kit:${k.param}`);
  // Ein Klang ohne Regler ist nur ein Blick: schmal. Steht in der Mitte sonst nichts, bekommt der Schlag den Platz.
  const mitte = s.mitte.map((g) => {
    if (g.kennung !== 'klang') return g;
    const regler = [...g.regler, ...eigen];
    return regler.length ? { ...g, regler } : { ...g, fest: BREITE.blick, r: { ...g.r, nurBlick: true } };
  });
  const gruppen = [
    { kennung: 'schlag', name: rolle.anzeigename, bild: 'schlag', regler: s.schlag, fest: mitte.every((g) => g.fest) ? `minmax(${BREITE.schlag}, 1fr)` : BREITE.schlag,
      r: s.schlag.includes('pitch.transposeSemitones') ? { lage: 'pitch.transposeSemitones' } : {} },
    ...mitte,
    { kennung: 'ausgang', name: 'Ausgang', symbol: 'ausgang', bild: 'ausgang', regler: [...(s.rand ?? []), 'raum', 'pegelDb'], fest: s.rand ? '168px' : BREITE.rand, r: s.rand ? { breite: s.rand[0] } : {} },
    { kennung: 'kit', name: 'Kit', symbol: 'pads', bild: 'kit', regler: alle.map((id) => `kit:${id}`), fest: BREITE.rand, r: Object.fromEntries(alle.map((id) => [KITROLLE[id] ?? id, `kit:${id}`])) },
  ].map((g) => ({ ...g, r: { ...g.r, rolle: rolle.rolle } }));
  const genannt = new Set(gruppen.flatMap((g) => [...g.regler, g.schalter].flat()));
  return {
    kennung: 'trommel', modell: 'trommel', form: 'schlag', eineReihe: true, gruppen, namen: NAMEN, stufeBild: STUFEN, stufenJe: STUFEN_JE,
    still: s.still ?? [], mitStufe: s.mitStufe, ruht: s.ruht,
    // Was dem ganzen Kit gehört, steht dort; und die Tafel der Aufnahmen trägt auch, was nur eine Melodie braucht.
    ohne: tafel.filter((p) => !genannt.has(p.id) && (p.sichtbar === 'gruppe' || rolle.klangart === 'bankpoly')).map((p) => p.id),
  };
}
