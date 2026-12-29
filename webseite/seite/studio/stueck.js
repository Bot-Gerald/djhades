// Die Stücke des Studios: je Stück ein Dokument, gebaut wie im Programm, nur im Speicher. Welche Takte laufen und wer welche Rolle spielen
// kann, sagt `band.js`.
import { werkPreset } from '../programm/js/geraet-katalog.js';
import { notenTeilAnwenden } from '../programm/js/seq-schreibweg.js';
import { ausSchlaegen } from '../programm/js/geraet-bild-schnipsel.js';
import { bandDokument, startwahl } from './band.js';
import { TEXT } from './texte.js';

export const MUSTER_ID = 'm1';
const LEER = Object.freeze([]);
/** So viele Spuren hat der Rechenkern. */
const PLAETZE = 64;
/** Womit ein Trommelgerät des Stücks die Trommeln belegt, die dort nicht vorkommen. */
const DAZU = { clubdrums: 'thanatos-club' };
/**
 * Um so viel verschiebt sich jedes Preset, das man ihr gibt: Ein anderer Klang soll die Mischung nicht umwerfen. Geräte und Rollen, die hier
 * fehlen, nehmen den Abstand ihrer Pegel.
 */
const EICHUNG = {};

const mitte = (x) => { const s = [...x].sort((a, b) => a - b), n = s.length; return n ? (s[(n - 1) >> 1] + s[n >> 1]) / 2 : 0; };
const klemmePegel = (db) => Math.min(0, Math.max(-60, Math.round(db * 100) / 100));

/** Das Dokument eines Stücks und die Presets darin. */
function baue(daten, katalog) {
  const p = bandDokument({ stueck: daten, katalog }), { liste } = p.extensions.beatgeraete, spuren = new Map(p.tracks.map((t) => [t.id, t]));
  const art = (g) => katalog.geraetearten.find((a) => a.art === g.art), tafel = (n) => katalog.klangarten.find((k) => k.name === n).parameter;
  const klaenge = [], abstand = new Map();
  for (const g of liste) {
    const a = art(g), original = g.preset.quelle === 'eigen', je = new Map(), pegel = (r) => spuren.get(r.spur).channel.gainDb;
    for (const r of g.rollen) {
      const ziel = original ? EICHUNG[daten.kennung]?.[r.spur] ?? pegel(r) - mitte(a.presets.map((x) => x.pegelDb[r.rolle]).filter(Number.isFinite)) : pegel(r) - werkPreset(a, g.preset.kennung).pegelDb[r.rolle];
      je.set(r.rolle, ziel);
    }
    je.set('sonst', mitte([...je.values()]));
    abstand.set(g.id, je);
    // Was `band.js` am Preset angepasst hat, gehört zum Stück: So steht es da, und dorthin geht es zurück.
    if (!original) { g.preset = { ...g.preset, geaendert: false }; continue; }
    // Der Klang des Stücks steht vorn in der Presetliste, unter dem Namen des Stücks und seiner Spur.
    const kennung = `stueck:${g.id}`;
    klaenge.push({ von: g.id, art: g.art, kennung, name: g.rollen.length > 1 ? daten.titel : `${daten.titel} · ${TEXT.spur(spuren.get(g.rollen[0].spur).name)}`,
      werte: Object.fromEntries(g.rollen.map((r) => [r.rolle, spuren.get(r.spur).content.instrument.parameters])), pegelDb: Object.fromEntries(g.rollen.map((r) => [r.rolle, pegel(r)])), raum: spuren.get(g.rollen[0].spur).channel.effectSend });
    g.preset = { quelle: 'werk', kennung, geaendert: false };
  }
  // Ein Trommelgerät kommt mit allen Trommeln: Wer eine Glocke setzen will, findet sie. Hinten angehängt, damit jede Spur des Stücks ihren Platz behält.
  for (const g of liste) {
    const a = art(g), da = new Set(g.rollen.map((r) => r.rolle)), klang = werkPreset(a, g.preset.kennung) ?? werkPreset(a, DAZU[g.art]);
    if (a.rollen.length < 2) continue;
    const gruppe = g.rollen.map((r) => spuren.get(r.spur).gruppe).find(Boolean) ?? 128 + liste.indexOf(g), weg = spuren.get(g.rollen[0].spur);
    for (const r of a.rollen) {
      if (da.has(r.rolle) || p.tracks.length >= PLAETZE) continue;
      const id = `${g.id}/${r.rolle}`, werte = klang.werte[r.rolle] ?? {};
      p.tracks.push({ id, name: r.anzeigename, enabled: true, channel: { gainDb: klemmePegel((klang.pegelDb[r.rolle] ?? -12) + abstand.get(g.id).get('sonst')), pan: 0, effectSend: weg.channel.effectSend, effects: [] },
        content: { kind: 'instrument', instrument: { name: r.klangart, ...r.spur, sampleSourceId: null, parameters: Object.fromEntries(tafel(r.klangart).map((q) => [q.id, werte[q.id] ?? q.vorgabe])) } },
        echo: 0, duck: 0, glanz: 0, zugDb: weg.zugDb, gruppe: r.choke ? gruppe : 0, kette: [], fahrten: [] });
      g.rollen.push({ rolle: r.rolle, spur: id });
    }
  }
  p.id = `web-${daten.kennung}`;
  p.globalSequencer.trackIds = p.tracks.map((t) => t.id);
  p.automation = p.tracks.flatMap((t) => t.fahrten.map(({ ziel, punkte }) => ({ id: `${t.id}#${ziel}`, targetId: t.id, parameter: ziel, enabled: true,
    points: Array.from({ length: punkte.length / 2 }, (_, i) => ({ id: String(i), at: { tick: punkte[2 * i], subTick: 0 }, value: punkte[2 * i + 1], curve: 'linear' })) })));
  p.patterns[0].automationIds = p.automation.map((b) => b.id);
  return { grund: p, klaenge, abstand };
}

/**
 * Die Stücke und ihr Schreibweg. `beiAenderung(projekt)` läuft nach jeder Änderung, vor den Fenstern. `kennt(pfad)` nennt Rate und Länge einer
 * geladenen Aufnahme.
 */
export function erstelleStueck(roh, { beiAenderung, kennt = () => null }) {
  // Die Presets einer Geräteart wechseln mit dem Gerät, das man sieht (`stelleKlaenge`). Darum gehört dieser Katalog dem Studio allein.
  const katalog = { ...roh, geraetearten: roh.geraetearten.map((a) => ({ ...a })) }, arten = new Map(katalog.geraetearten.map((a) => [a.art, a]));
  /** Kennung → `{ grund, klaenge, abstand, start, jetzt }`: Wer zu einem Stück zurückkommt, findet es, wie er es verließ. */
  const akten = new Map(), abos = new Set();
  let akte = null, zaehler = 0;
  const p = () => akte.jetzt, geraet = (id) => p().extensions.beatgeraete.liste.find((g) => g.id === id);
  const setze = (neu) => {
    if (!neu || neu === akte.jetzt) return;
    akte.jetzt = neu;
    beiAenderung(neu);
    for (const f of [...abos]) f('eigen');
  };
  const abstandVon = (g, rolle) => akte.abstand.get(g.id).get(rolle) ?? akte.abstand.get(g.id).get('sonst');
  const schiebe = (pegelDb, g, mal) => Object.fromEntries(Object.entries(pegelDb ?? {}).map(([r, db]) => [r, db + mal * abstandVon(g, r)]));
  const geklemmt = (pegelDb) => Object.fromEntries(Object.entries(pegelDb).map(([r, db]) => [r, klemmePegel(db)]));

  /** Alle Presets, die dieses Gerät haben kann, jedes so laut, wie es an seiner Stelle passt. */
  function klaengeFuer(g) {
    const ausDemStueck = akte.klaenge.filter((k) => k.art === g.art).map((k) => (k.von === g.id ? k : { ...k, pegelDb: geklemmt(schiebe(schiebe(k.pegelDb, { id: k.von }, -1), g, 1)) }));
    return [...ausDemStueck, ...roh.geraetearten.find((a) => a.art === g.art).presets.map((x) => ({ ...x, pegelDb: geklemmt(schiebe(x.pegelDb, g, 1)) }))];
  }
  const mitGeraet = (id, fn) => { const l = p().extensions.beatgeraete; return { ...p().extensions, beatgeraete: { ...l, liste: l.liste.map((g) => (g.id === id ? fn(g) : g)) } }; };

  /** Ein Preset auf alle Rollen eines Geräts. Der Raum bleibt, wie er steht. Der eigene Klang des Geräts bringt auch seine Fahrten zurück. */
  function presetAnwenden(g, kennung) {
    const zurueck = akte.grund.extensions.beatgeraete.liste.find((x) => x.id === g.id).preset.kennung === kennung, klang = werkPreset({ presets: klaengeFuer(g) }, kennung);
    if (!klang) return p();
    const rolle = new Map(g.rollen.map((r) => [r.spur, r.rolle])), grund = zurueck ? new Map(akte.grund.tracks.map((t) => [t.id, t])) : null;
    return { ...p(),
      tracks: p().tracks.map((t) => {
        const r = rolle.get(t.id), i = t.content.instrument, alt = grund?.get(t.id);
        if (!r) return t;
        const werte = alt ? alt.content.instrument.parameters : klang.werte?.[r], db = alt ? alt.channel.gainDb : klang.pegelDb?.[r];
        return { ...t, content: { ...t.content, instrument: { ...i, parameters: { ...i.parameters, ...werte } } }, channel: { ...t.channel, gainDb: Number.isFinite(db) ? db : t.channel.gainDb } };
      }),
      automation: zurueck ? p().automation.map((b) => (rolle.has(b.targetId) && !b.enabled ? { ...b, enabled: true } : b)) : p().automation,
      extensions: mitGeraet(g.id, (x) => ({ ...x, preset: { quelle: 'werk', kennung, geaendert: false } })) };
  }

  /** Eine andere Aufnahme für ein Gerät: ihr Fenster und ihre Schläge als Schnipsel. */
  function neueAufnahme({ geraet: id, quelle: { pfad, name }, ausschnitt, einsaetze = [] }) {
    const d = kennt(pfad), spur = geraet(id)?.rollen[0]?.spur;
    if (!d || !spur) return p();
    const quelle = `quelle-${pfad}`, ab = ausschnitt?.anfang ?? 0, frames = ausschnitt?.laenge ?? d.frames, schnipsel = ausSchlaegen(einsaetze, { ab, frames, rate: d.rate });
    return { ...p(),
      sources: [...p().sources.filter((q) => q.id !== quelle), { id: quelle, name, location: pfad, format: { sampleRate: d.rate, frames: d.frames, channels: 1 } }],
      tracks: p().tracks.map((t) => {
        if (t.id !== spur) return t;
        const { schnipsel: _s, sampleAusschnitt: _a, ...rest } = t.content.instrument.parameters;
        return { ...t, content: { ...t.content, instrument: { ...t.content.instrument, sampleSourceId: quelle, parameters: { ...rest, schnipsel, ...(ausschnitt ? { sampleAusschnitt: { abtastrate: d.rate, ...ausschnitt } } : {}) } } } };
      }) };
  }

  const schreibweg = {
    projekt: p,
    noten: (m) => p().patterns.find((x) => x.id === m)?.notes ?? LEER,
    aendereNoten({ ziel, weg = [], setzen = [] }) {
      setze({ ...p(), patterns: p().patterns.map((m) => (m.id === ziel.muster ? { ...m, notes: notenTeilAnwenden(m.notes, { weg, setzen }) } : m)) });
      return { geaendert: true, bestaetigt: Promise.resolve() };
    },
    async tat(rumpf, lokal) {
      if (rumpf.tat === 'geraetPreset') setze(presetAnwenden(geraet(rumpf.geraet), rumpf.kennung));
      else if (rumpf.tat === 'geraetMaterial' && rumpf.quelle) setze(neueAufnahme(rumpf));
      else setze(lokal?.(p()) ?? p());
    },
    async dokument(lokal) { setze(lokal(p())); },
    neueKennung: () => `n${(zaehler += 1)}`,
    zustand: () => 'gesichert',
    abonniere(f) { abos.add(f); return () => abos.delete(f); },
  };

  return {
    schreibweg, katalog, arten, projekt: p, geraet,
    /** Macht ein Stück zum laufenden. */
    nimm(kennung, daten) {
      if (!akten.has(kennung)) { const neu = baue(daten, roh); akten.set(kennung, { ...neu, jetzt: neu.grund, start: startwahl(neu.grund) }); }
      akte = akten.get(kennung);
    },
    kennt: (kennung) => akten.has(kennung),
    band: () => p().extensions.band,
    ticks: () => p().patterns[0].length.tick,
    /** Wer im Original spielt, je Rolle die Gerätearten. */
    start: () => akte.start,
    /** Stellt die Presetliste auf das Gerät, das gleich zu sehen ist: Alle Fenster einer Art lesen dieselbe. */
    stelleKlaenge(id) { const g = geraet(id); arten.get(g.art).presets = klaengeFuer(g); },
    /** Der Raum steht nach dem Loslassen des Knopfs im Dokument: `sends` ist Stimme → Anteil. */
    setzeRaum(sends) {
      const nr = p().globalSequencer.trackIds;
      setze({ ...p(), tracks: p().tracks.map((t) => { const w = sends.get(nr.indexOf(t.id)); return w === undefined || w === t.channel.effectSend ? t : { ...t, channel: { ...t.channel, effectSend: w } }; }) });
    },
  };
}
