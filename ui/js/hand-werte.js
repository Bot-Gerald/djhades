// Was die Hand an einem Regler sendet, und was davon im Projekt stünde, hätte sie in diesem Augenblick losgelassen.
//
// Geschrieben wird ein Regler erst beim Loslassen.
import { CLUB_REGLER, clubKennung } from './clubfilter-fahrt.js';
import { fxAus, fxEffekt, fxKennung } from './effekt-fahrt.js';
import { bahnenImMuster, traegtMusterKlang } from './geraet-musterklang.js';
import { spurVon, spurVonStimme } from './geraet-regler.js';
import { kettenfahrtFuehrt } from './kettenfahrt.js';
import { LIVE_KENNUNG } from './seq-mixer-modell.js';
import { geraeteListe, spurGeraete } from './seq-geraete-rack.js';

/** Die Regler eines Zugs im Mixer, wie sie am Draht heißen. Stumm, Solo und die Schalter sind Klicks und sofort geschrieben. */
const ZUGFELD = new Map(['raum', 'delay', 'glanz', 'duckDb', 'duckLaenge', 'pan', 'breite', 'weite', 'pegelDb'].map((f) => [LIVE_KENNUNG[f], f]));
const BAND = { low: 'tief', mid: 'mitte', high: 'hoch' };

/** Echo und Hall eines Kanals, der die alte Sendkopplung noch trägt, gehen als Mix mal Send hinaus (`effektLiveBefehl`). */
function effektWert(projekt, spur, b) {
  const kanal = spurVon(projekt, spur)?.channel, send = kanal?.effectSend;
  const gekoppelt = b.param === 'mix' && kanal?.legacyParameters?.lv2SerialEffects !== true && send > 0
    && ['echo', 'hall'].includes(fxEffekt(projekt, spur, { effektId: b.effekt })?.kind);
  return gekoppelt ? b.wert / send : b.wert;
}

/** Die Werte eines Befehls der Oberfläche als `[{ spur, kennung, wert, haelt, bahnen, fuehrt }]`; leer, wenn er keinen Regler des
 *  globalen Sequenzers stellt. `muster` klingt gerade, `kette` ist die Stelle im Stück (`kettenLage`). */
export function handAusBefehl(projekt, b, { muster = null, kette = null } = {}) {
  const deck = b.type === 'effektParam' ? b.ziel?.seqDeck : b.seqDeck;
  if (!projekt || (deck && deck !== 'global')) return [];
  const haelt = typeof b.griff === 'boolean' ? b.griff : null;
  const eine = (spur, kennung, wert) => {
    if (!spur || !Number.isFinite(wert)) return [];
    const bahnen = bahnenImMuster(projekt, [spur], kennung, muster);
    // Losgelassen, ohne sie auszuschalten, führt die Fahrt wieder; am Effekt sagt das der Befehl nicht. Und über einer Fahrt des
    // Stücks leiht sich die Hand das Clubfilter nur.
    const fuehrt = (haelt === false && !b.fahrtAus && b.type !== 'effektParam' && bahnen.length > 0) || kettenfahrtFuehrt(projekt, [spur], kennung, kette);
    return [{ spur, kennung, wert, haelt, bahnen, fuehrt }];
  };
  const jede = (kennung, wert) => [b.stimme, ...(b.stimmen ?? [])].flatMap((s) => eine(spurVonStimme(projekt, typeof s === 'number' ? s : String(s)), kennung, wert));
  switch (b.type) {
    case 'seqGeraetParam': return jede(b.param, b.wert);
    case 'seqStimmeGain': return jede('pegelDb', b.gainDb);
    case 'seqVoiceFilter': return jede('kanal/filter', b.stellung);
    case 'seqVoiceEq': return BAND[b.band] ? jede(`kanal/${BAND[b.band]}`, b.wert) : [];
    case 'effektParam': {
      const spur = b.ziel?.art === 'stimme' ? projekt.globalSequencer?.trackIds?.[b.ziel.stimme] : null;
      // Jeder Schritt des Takttors ist ein eigener Wert; sein Platz steht im Kode (`schrittKode`).
      return spur ? eine(spur, fxKennung(b.effekt, b.param === 'step' ? `step:${Math.floor(b.wert / 32768)}` : b.param), effektWert(projekt, spur, b)) : [];
    }
    case 'seqMixRegler': {
      // „Mitte auf 1“ wartet auf seinen Takt und ist keine Bewegung der Hand.
      if (b.start) return [];
      if (b.stimme !== undefined && b.stimme !== null) return ZUGFELD.has(b.regler) ? jede(`zug/${ZUGFELD.get(b.regler)}`, b.wert) : [];
      if (b.regler.startsWith('spur.') || b.regler.startsWith('send.')) return [];
      return eine(clubKennung(projekt), CLUB_REGLER[b.regler] ? b.regler : `mix/${b.regler}`, b.wert);
    }
    default: return [];
  }
}

/** Die Taten zu `werte` (`handBei` im Gedächtnis), als wäre jeder Regler in `muster` losgelassen worden. */
export function handTaten(projekt, werte, muster) {
  const geraete = spurGeraete(geraeteListe(projekt)), club = clubKennung(projekt), eigen = muster && traegtMusterKlang(projekt) ? { muster } : {};
  const jeGeraet = new Map(), jeKanal = new Map(), effekte = [], mix = { tat: 'seqMix' };
  const hole = (karte, schluessel, neu) => karte.get(schluessel) ?? karte.set(schluessel, neu).get(schluessel);
  const aus = (rumpf, bahnen) => { if (bahnen.length) rumpf.fahrtenAus = [...new Set([...(rumpf.fahrtenAus ?? []), ...bahnen])]; };
  for (const { spur, kennung, wert, bahnen = [] } of werte) {
    const [art, feld] = kennung.split('/'), g = geraete.get(spur), fx = fxAus(kennung);
    if (fx) { const e = { tat: 'kanalWert', spur, effekt: fx.effektId, regler: { [fx.feld.split(':')[0]]: wert } }; aus(e, bahnen); effekte.push(e); }
    else if (art === 'zug') ((mix.spuren ??= {})[spur] ??= {})[feld] = wert;
    else if (art === 'mix' && feld === 'duck.depthDb') mix.duckReturnDb = wert;
    else if (art === 'mix' || spur === club) { (mix.regler ??= {})[feld ?? kennung] = wert; if (!feld) aus(mix, bahnen); }
    else if (art === 'kanal' || !g) {
      if (art !== 'kanal' && kennung !== 'pegelDb') continue;
      const k = hole(jeKanal, spur, { tat: 'kanalWert', spur });
      if (kennung === 'pegelDb') k.pegelDb = wert; else if (feld === 'filter') k.filter = wert; else (k.eq ??= {})[feld] = wert;
    } else {
      const r = hole(jeGeraet, g.geraet.id, { tat: 'geraetWerte', geraet: g.geraet.id, ...eigen });
      if (kennung === 'pegelDb') (r.pegelDb ??= {})[g.rolle] = wert; else ((r.werte ??= {})[g.rolle] ??= {})[kennung] = wert;
      aus(r, bahnen);
    }
  }
  return [...jeGeraet.values(), ...(Object.keys(mix).length > 1 ? [mix] : []), ...jeKanal.values(), ...effekte];
}
