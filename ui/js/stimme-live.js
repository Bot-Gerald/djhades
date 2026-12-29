// Eine Gerätespur kommt oder geht mitten im Lauf, ohne dass der Beat stolpert.
//
// Das volle Klangladen stellt an einer Adresse alles neu und ersetzt dabei den klingenden Plan an einer geschätzten Stelle.
import { adresseVonSpur } from './geraet-regler.js';
import { stimmwahl } from './protocol.js';
import { LIVE_KENNUNG, breitePaar, istSummenregler, klangwerte, laeuftVorbei, mixVon, reglerWert, spurwerte, tore } from './seq-mixer-modell.js';
import { klangSchluessel } from './seq-projekt.js';

const MODUS = Object.freeze({ poly: 'poly', monoRetrigger: 'mono', legato: 'legato' });
const ZUG = Object.freeze(['pegelDb', 'pan', 'breite', 'weite', 'raum', 'delay', 'glanz', 'duckDb', 'duckLaenge']);

const spurListe = (projekt) => projekt?.globalSequencer?.trackIds ?? [];
const spurVon = (projekt, id) => projekt.tracks.find((t) => t.id === id);
/** Lässt sich die Spur allein mit Reglern stellen: eine Gerätestimme ohne Aufnahme, ohne Effekte, EQ und Filter dahinter? */
function schlicht(t) {
  const i = t?.content?.instrument, k = klangwerte(t);
  return !!i && !i.sampleSourceId && i.name !== 'slicepoly' && Object.keys(i.parameters ?? {}).some((x) => x.includes('.')) && !t.channel?.effects?.length && k.tief === 0.5 && k.mitte === 0.5 && k.hoch === 0.5 && k.filter === 0;
}
/** Was der Mix nur mit dem vollen Klangladen wechselt: die Fassung der Summe, und ob ein Preset sie stellt. Alles andere hat einen Befehl. */
const form = (projekt) => { const s = mixVon(projekt, 'global').summe ?? {}; return `${s.fassung ?? 1}|${s.preset ? 'preset' : ''}`; };
/** Das Projekt ohne diese Spuren und alles, was an ihnen hängt: Gerät, Leitung, Platz im Stück. Vom Mix bleibt, was keinen Befehl hat. */
function ohne(projekt, weg) {
  const bleibt = (id) => !weg.has(id), port = (p) => p?.kind !== 'track' || bleibt(p.id), liste = projekt.extensions?.beatgeraete?.liste ?? [];
  return { ...projekt, tracks: projekt.tracks.filter((t) => bleibt(t.id)), routes: projekt.routes?.filter((r) => port(r.from) && port(r.to)), arrangements: projekt.arrangements?.map((x) => ({ ...x, trackIds: x.trackIds?.filter(bleibt) })),
    extensions: { ...projekt.extensions, beatgeraete: { liste: liste.filter((g) => !(g.rollen ?? []).some((r) => weg.has(r?.spur))) } }, globalSequencer: { ...projekt.globalSequencer, trackIds: spurListe(projekt).filter(bleibt), state: { ...projekt.globalSequencer.state, mix: { form: form(projekt) } } } };
}

export function neueSpuren(vorher, nachher) {
  const a = spurListe(vorher), b = spurListe(nachher), alt = a.filter((id, i) => b[i] !== id), neu = b.filter((id, i) => a[i] !== id), anders = new Set([...alt, ...neu]);
  // Steht eine in beiden Listen, rückte sie. Bleibt keine auf ihrem Platz, ist es ein anderes Stück.
  if (!anders.size || anders.size < alt.length + neu.length || alt.length === a.length) return null;
  if (!alt.every((id) => schlicht(spurVon(vorher, id))) || !neu.every((id) => schlicht(spurVon(nachher, id)))) return null;
  return klangSchluessel(ohne(vorher, anders)) === klangSchluessel(ohne(nachher, anders)) ? neu : null;
}

/** Klang und Pegel einer Spur als Befehle. */
function klangBefehle({ content: { instrument: i }, channel }, stimme) {
  return [{ type: 'seqKlang', stimme, klang: i.name }, { type: 'seqSpielweise', stimme, modus: MODUS[i.voiceMode] ?? 'poly' }, { type: 'seqChoke', stimme, gruppe: i.chokeGroup ?? 0 },
    ...Object.entries(i.parameters).filter(([, wert]) => Number.isFinite(wert)).map(([param, wert]) => ({ type: 'seqGeraetParam', stimme, param, wert })), { type: 'seqStimmeGain', stimme, gainDb: channel?.gainDb ?? 0 }];
}
/** Ihr Zug im Mix; `offen`: weder stumm noch neben einem Solo. */
function zugBefehle(projekt, spur, stimme, offen) {
  // Breite und Weite, wie sie im Stück stehen: `spurwerte` nennt die eine Zahl am Regler, und damit klänge eine offene Hat mono.
  const w = { ...spurwerte(projekt, 'global', spur), ...breitePaar(mixVon(projekt, 'global').spuren?.[spur.id]) }, regler = (name, wert) => ({ type: 'seqMixRegler', regler: name, stimme, wert });
  return [{ type: 'seqVoiceSend', stimme, send: spur.channel?.effectSend ?? 0 }, regler('spur.tor', offen ? 1 : 0), regler('spur.fuehrt', w.fuehrt ? 1 : 0), regler('spur.vorbei', laeuftVorbei(projekt, 'global', spur) ? 1 : 0),
    ...ZUG.map((feld) => regler(LIVE_KENNUNG[feld], w[feld]))];
}
function mixBefehle(projekt, regler) {
  const mix = mixVon(projekt, 'global'), quelle = mix.duckQuelle ? adresseVonSpur(projekt, mix.duckQuelle) : null, stelle = (name, wert) => ({ type: 'seqMixRegler', regler: name, wert });
  return [...(mix.summe?.preset ? [{ type: 'seqSummePreset', preset: mix.summe.preset }] : []), { type: 'seqSummeAktiv', an: mix.summe?.aktiv === true },
    quelle ? { ...stelle('duck.source', 1), stimme: stimmwahl(quelle.stimme) } : stelle('duck.source', 0), stelle('duck.depthDb', mix.duckReturnDb ?? 0), ...[...regler].map((k) => stelle(k, reglerWert(projekt, 'global', k)))];
}
/** Welchen Wert ein Befehl stellt: Zwei mit derselben Marke lösen sich ab. */
const marke = (b) => `${b.type}|${b.param ?? b.regler ?? ''}`;

/** @param {{ sende: (befehl: object) => unknown }} w `sende` geht an der Fahrtaufnahme vorbei: Das hier ist keine Hand am Regler */
export function erstelleStimmenLive({ sende }) {
  const neue = new Set(), gesagt = new Map(), mixGesagt = new Map(), regler = new Set();
  /** Der Stand und die Spurliste, für die das gilt. */
  let wartet = false, gesehen = null, liste = '', gestalt = '', verrueckt = false, musterKlang = null;
  const vergiss = () => { wartet = verrueckt = false; gesehen = null; for (const m of [neue, gesagt, mixGesagt, regler]) m.clear(); };
  /** Sagt der Engine, was anders ist als zuletzt; `still` merkt es nur. */
  function gleiche(projekt, still = false) {
    const offen = tore(projekt, 'global'), sage = (da, b) => { const text = JSON.stringify(b); if (da.get(marke(b)) === text) return false; da.set(marke(b), text); if (!still) sende({ ...b, seqDeck: null }); return true; };
    gesehen = projekt; liste = spurListe(projekt).join(); gestalt = form(projekt);
    for (const id of spurListe(projekt)) {
      const spur = spurVon(projekt, id), stimme = stimmwahl(adresseVonSpur(projekt, id).stimme), da = gesagt.get(id) ?? gesagt.set(id, new Map()).get(id);
      for (const b of [...(neue.has(id) ? klangBefehle(spur, stimme) : []), ...zugBefehle(projekt, spur, stimme, offen.get(id))]) sage(da, b);
    }
    for (const k of Object.keys(mixVon(projekt, 'global').regler ?? {})) regler.add(k);
    // Ein Preset stellt die ganze Summe neu; was das Stück davon abweichend hat, kommt danach noch einmal.
    for (const b of mixBefehle(projekt, regler)) if (sage(mixGesagt, b) && b.type === 'seqSummePreset') for (const k of regler) if (istSummenregler(k)) mixGesagt.delete(`seqMixRegler|${k}`);
  }
  return {
    /** Klingt etwas, das die Engine erst mit dem nächsten Klangladen ganz kennt? */
    wartet: () => wartet,
    vergiss,
    /** Eine frische Seite trifft auf ein laufendes Stück: Welche Spuren die Engine nur so bekam, sagt niemand. Also gilt jede als neu. */
    nimmAuf(projekt) { vergiss(); for (const id of spurListe(projekt)) if (schlicht(spurVon(projekt, id))) neue.add(id); wartet = true; gleiche(projekt, true); },
    /** Bringt die Engine von `vorher` auf `nachher`. `false`: Dafür ist das volle Klangladen nötig, und gesagt ist nichts. */
    wechsle(vorher, nachher) {
      const neu = neueSpuren(vorher, nachher);
      if (!neu) return false;
      if (!wartet) gleiche(vorher, true);
      const da = new Set(spurListe(nachher));
      for (const id of [...gesagt.keys()]) if (!da.has(id)) { gesagt.delete(id); neue.delete(id); }
      for (const id of neu) neue.add(id);
      if (spurListe(vorher).some((id, i) => spurListe(nachher)[i] !== id)) { verrueckt = true; musterKlang = JSON.stringify(nachher.extensions?.musterKlang ?? null); }
      sende({ type: 'seqVoices', anzahl: da.size, seqDeck: null });
      wartet = true;
      gleiche(nachher);
      return true;
    },
    /**
     * Nach jeder Änderung, sobald sie in der Sicht steht, und nach jedem Schritt zurück. `false`: Daran ist etwas, das erst das volle Klangladen
     * bringt.
     */
    zieheNach(projekt) {
      // Eine Note lässt Spuren, Mix und Klang stehen, wie sie sind.
      if (!wartet || !projekt || (projekt.tracks === gesehen?.tracks && projekt.globalSequencer === gesehen.globalSequencer && projekt.extensions === gesehen.extensions) || spurListe(projekt).join() !== liste) return true;
      // Den Klang je Muster zieht der Folger nur nach, solange jede geladene Spur auf ihrem Platz sitzt.
      if (form(projekt) !== gestalt || (verrueckt && JSON.stringify(projekt.extensions?.musterKlang ?? null) !== musterKlang)) return false;
      gleiche(projekt);
      return true;
    },
  };
}
