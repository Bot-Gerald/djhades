// Die Stücke der Seite im kleinen Format: vom ersten Muster („Original“) jedes Startprojekts nur, was klingt und was man sieht.
//
// Was sich vorab ausrechnen lässt, ist ausgerechnet: Der Klang des Musters (`extensions.musterKlang`) steht schon in den Reglern und im Pegel,
// ausgeschaltete Fahrten und stumme Spuren fehlen.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HIER = path.dirname(fileURLToPath(import.meta.url)), BAUM = path.dirname(HIER);
export const STUECKE = ['spacerace', 'spacechase', 'spacedrive', 'hades110', 'orion137', 'galaxy144'];
const TAKT = 3840, SCHRITT = 240;
const lies = (...p) => JSON.parse(fs.readFileSync(path.join(BAUM, ...p), 'utf8'));
/** Der Gerätekatalog, wie ihn das Programm ausgibt (`GET /geraete`). */
let katalog = null;
const geraete = () => (katalog ??= lies('proben/geraete/katalog.json'));

/** Die kürzeste Zahl, die im Kern (32 Bit) denselben Wert ergibt. */
export function kurz(x) {
  const soll = Math.fround(x);
  for (let n = 1; n < 10; n += 1) { const y = Number(x.toPrecision(n)); if (Math.fround(y) === soll) return y; }
  return x;
}

// ── Familien ─────────────────────────────────────────────────────────────────
const ALT = { kick: 'trommeln', snare: 'trommeln', clap: 'trommeln', hihat: 'trommeln', tom: 'trommeln', rim: 'trommeln', bass: 'bass', sub: 'bass', acid: 'acid', lead: 'synth', pad: 'synth', epiano: 'instrument', noise: 'uebergang' };
/** Lethe spielt Bässe und Melodien: Die mittlere Tonhöhe entscheidet, wie sie klingt (`stimmung`: Halbtöne, um die der Klang verstimmt ist). */
const istTief = (noten, stimmung) => { const t = noten.map((n) => n.pitch).sort((a, b) => a - b); return t[t.length >> 1] + stimmung < 52; };
function familieVon(art, klang, name, noten, stimmung = 0) {
  if (/riser|impact|sweep|fall\b/i.test(name)) return 'uebergang';
  if (!art) return /chor/i.test(name) ? 'stimme' : ALT[klang] ?? 'synth';
  if (art.art === 'acidbass') return 'acid';
  if (art.art === 'monosynth') return istTief(noten, stimmung) ? 'bass' : 'synth';
  if (['strings', 'brass', 'guitar', 'keys', 'tutti'].includes(art.art)) return 'instrument';
  return art.familie;
}

// ── Noten ────────────────────────────────────────────────────────────────────
/** Die Noten einer Spur, geordnet wie im Plan der Engine: nach Tick, auf demselben Tick nach ihrer Kennung (davon hängt ab, welcher Ton eines
 *  Akkords welchen Zufall bekommt). Ein Wirbel wird zu seinen Schlägen, wie in `append_note` (`engine/src/projekt/planung/compiler.rs`). */
function notenVon(noten, ende) {
  const aus = [];
  for (const n of [...noten].sort((a, b) => a.start.tick - b.start.tick || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))) {
    if (n.start.subTick || n.duration.subTick || n.flam || n.chance != null || n.silbe) throw new Error(`Note ${n.id}: Das kleine Format kennt keine Bruchteile, Flams, Chancen und Silben.`);
    const ab = n.start.tick, bis = Math.min(ab + n.duration.tick, ende), schlaege = Math.max(1, n.ratchet ?? 1), fenster = Math.min(n.duration.tick, SCHRITT);
    for (let q = 0; q < schlaege; q += 1) {
      const von = ab + Math.floor(fenster * q / schlaege), zu = q + 1 < schlaege ? ab + Math.floor(fenster * (q + 1) / schlaege) : bis;
      if (von < ende) aus.push([von, Math.max(1, zu - von), n.pitch, n.velocity]);
    }
  }
  return aus.sort((a, b) => a[0] - b[0]).flat();
}

// ── Zufall ───────────────────────────────────────────────────────────────────
/** Die Saat einer Gerätespur: `spursaat` in `engine/src/projekt/geraete.rs`. */
function spursaat(geraet, rolle) {
  let h = 0x811C9DC5;
  for (const b of Buffer.from(geraet, 'utf8')) h = Math.imul(h ^ b, 0x01000193) >>> 0;
  let z = ((h ^ rolle) + 0x9E3779B9) >>> 0;
  z = Math.imul(z ^ (z >>> 16), 0x85EBCA6B) >>> 0;
  z = Math.imul(z ^ (z >>> 13), 0xC2B2AE35) >>> 0;
  return ((z ^ (z >>> 16)) >>> 0) || 1;
}

// ── Klang ────────────────────────────────────────────────────────────────────
/** Die Regler einer Spur, soweit sie von der Vorgabe abweichen; begrenzt und gerastet wie `wert_pruefen` im Katalog der Engine. */
function werteVon(tafel, ...saetze) {
  const aus = {};
  for (const p of tafel.parameter) {
    let w = p.vorgabe;
    for (const s of saetze) if (Number.isFinite(s?.[p.id])) w = p.stufen ? Math.min(Math.max(Math.round(s[p.id]), 0), p.stufen.length - 1) : Math.min(Math.max(s[p.id], p.min), p.max);
    if (Math.fround(w) !== Math.fround(p.vorgabe)) aus[p.id] = kurz(w);
  }
  return aus;
}
function fahrtenVon(projekt, muster, spur, tafel) {
  const aus = [];
  for (const id of muster.automationIds ?? []) {
    const f = projekt.automation.find((a) => a.id === id);
    if (!f?.enabled || f.targetId !== spur.id || !f.points.length) continue;
    const ziel = f.parameter === 'gain' || f.parameter === 'linear_gain' ? 'linearGain' : f.parameter;
    if (f.effectId || (ziel !== 'linearGain' && !tafel.parameter.some((p) => p.id === ziel))) throw new Error(`${spur.name}: Die Fahrt auf „${f.parameter}“ kennt der Browserkern nicht.`);
    if (f.points.some((p) => p.curve !== 'linear' || p.at.subTick)) throw new Error(`${spur.name}/${ziel}: Der Browserkern fährt nur gerade, auf ganzen Ticks.`);
    if (aus.some((x) => x.ziel === ziel)) throw new Error(`${spur.name}/${ziel}: zwei Fahrten auf demselben Regler.`);
    aus.push({ ziel, punkte: f.points.flatMap((p) => [p.at.tick, kurz(p.value)]) });
  }
  return aus;
}
function ketteVon(kanal, name) {
  return kanal.effects.filter((e) => e.enabled && !e.bypassed && e.mix > 0).map((e) => {
    if (e.kind !== 'distortionChain') throw new Error(`${name}: Den Effekt „${e.kind}“ kennt der Browserkern nicht.`);
    return { art: e.kind, mix: kurz(e.mix), werte: Object.fromEntries(Object.entries(e.parameters).map(([k, w]) => [k, kurz(w)])) };
  });
}
/** Der EQ der Spur als drei Faktoren (Tiefen, Mitten, Höhen); neutral fehlt er. Dieselbe Kennlinie wie `knopf_zu_gain` in `engine/src/audio/dsp/eq.rs`. */
function eqVon({ eq, isolator, filter: f }) {
  if (eq.every((u) => u === 0.5)) return {};
  return { eq: eq.map((u) => kurz(u >= 0.5 ? 10 ** (f.boostDb * (u - 0.5) / 10) : isolator ? (2 * u) ** 2 : 10 ** (f.cutDb * (0.5 - u) / 10))) };
}
/** Was am Kanal steht, aber der Browserkern nicht rechnet, soll auffallen und nicht still fehlen. */
function pruefeKanal(k, name) {
  if (k.filter.position !== 0 || k.trimDb || k.effectSend || k.mute || k.solo) throw new Error(`${name}: Filter, Trim, Send A, Stumm und Solo kennt das kleine Format nicht.`);
  if (k.eq.some((u) => u !== 0.5) && k.filter.crossoverHz.join() !== '250,2500') throw new Error(`${name}: Der Isolator im Browser trennt bei 250 und 2500 Hz.`);
}

/** Baut das kleine Format eines Stücks aus seinem Startprojekt. */
export function baueStueck(kennung) {
  if (!STUECKE.includes(kennung)) throw new Error(`Dieses Stück gibt es nicht: ${kennung}`);
  const p = lies('ui', 'startprojekte', `${kennung}.json`), seq = p.globalSequencer, muster = p.patterns.find((m) => m.id === seq.state.patternIds[0]);
  const ende = muster.length.tick, takte = ende / TAKT, liste = p.extensions.beatgeraete?.liste ?? [], saetze = new Map();
  if (!Number.isInteger(takte) || p.meters.some((m) => m.numerator !== 4 || m.denominator !== 4)) throw new Error(`${kennung}: nur ganze Takte zu vier Vierteln.`);
  for (const g of Object.values(p.extensions.musterKlang?.muster?.[muster.id]?.geraete ?? {})) for (const [id, s] of Object.entries(g.spuren)) saetze.set(id, s);
  const rollen = new Map(liste.flatMap((g) => g.rollen.map((r) => [r.spur, { geraet: g, rolle: r.rolle }])));
  const mix = seq.state.mix ?? {}, spuren = [];
  let mitGeraet = false;
  // Die Reihenfolge der Spuren entscheidet auf demselben Tick, wer zuerst schlägt (und welche Hat die andere abschneidet).
  for (const id of seq.trackIds) {
    const t = p.tracks.find((x) => x.id === id), noten = muster.notes.filter((n) => n.trackId === id);
    if (!t.enabled || !noten.length) continue;
    const i = t.content.instrument, r = rollen.get(id), art = r && geraete().geraetearten.find((a) => a.art === r.geraet.art);
    const spur = { id, name: t.name, familie: familieVon(art, i.name, t.name, noten), geraet: art?.art ?? null, rolle: r?.rolle ?? null, noten: notenVon(noten, ende) };
    if (art) {
      mitGeraet = true;
      pruefeKanal(t.channel, t.name);
      const tafel = geraete().klangarten.find((k) => k.name === i.name), satz = saetze.get(id), w = mix.spuren?.[id] ?? {}, werte = werteVon(tafel, i.parameters, satz?.werte);
      spur.familie = familieVon(art, i.name, t.name, noten, werte['lethe.tuneSemitones']);
      if ((w.breite ?? 1) !== 1 || w.weite || w.fuehrt || (w.duckLaenge ?? 1) !== 1) throw new Error(`${t.name}: Breite, Weite, Führung und eigene Pumplänge kennt das kleine Format nicht.`);
      Object.assign(spur, {
        klang: { name: i.name, werte },
        einmal: i.noteMode === 'oneShot', gruppe: i.chokeGroup ?? 0, saat: spursaat(r.geraet.id, art.rollen.findIndex((x) => x.rolle === r.rolle)),
        pegelDb: kurz(Math.min(Math.max(satz?.pegelDb ?? t.channel.gainDb, -60), satz ? 0 : 12)), pan: kurz(t.channel.pan), zugDb: kurz(w.pegelDb ?? 0),
        raum: kurz(w.raum ?? 0), echo: kurz(w.delay ?? 0), glanz: kurz(w.glanz ?? 0), duckDb: kurz(w.duckDb ?? 0),
        ...eqVon(t.channel), kette: ketteVon(t.channel, t.name), fahrten: fahrtenVon(p, muster, t, tafel),
      });
    }
    spuren.push(spur);
  }
  return { kennung, titel: p.name, bpm: seq.state.tempoBpm, takte, spuren, mix: mitGeraet ? mixVon(mix, spuren) : null };
}

/** Der Mischer ohne das, was niemand hört: die Regler des Glanzes, in den keine Spur etwas schickt. Was hier fehlt, steht auf seiner Vorgabe
 *  (`hades_grundstellung` im Kern). */
function mixVon(mix, spuren) {
  if (!mix.summe?.aktiv || mix.summe.fassung !== 2 || (mix.summe.preset ?? 'sauber') !== 'sauber') throw new Error('Der Browserkern kennt nur die Summenkette in Fassung 2 mit dem Preset „sauber“.');
  if (spuren.some((s) => s.glanz)) throw new Error('Den Glanz (Rückweg D) rechnet der Browserkern nicht.');
  const regler = {};
  for (const [k, w] of Object.entries(mix.regler ?? {})) {
    if (!k.startsWith('melinoe.') && !k.startsWith('weich.')) regler[k] = kurz(w);
  }
  return { quelle: spuren.some((s) => s.id === mix.duckQuelle) ? mix.duckQuelle : null, rueckwegDb: kurz(mix.duckReturnDb ?? 0), regler };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { gzipSync } = await import('node:zlib'), ziel = process.argv[2];
  for (const k of STUECKE) {
    const s = baueStueck(k), t = JSON.stringify(s);
    if (ziel) { fs.mkdirSync(ziel, { recursive: true }); fs.writeFileSync(path.join(ziel, `stueck-${k}.json`), t); }
    console.log(`${k.padEnd(11)} ${s.bpm} BPM, ${s.takte} Takte, ${s.spuren.length} Spuren, ${s.spuren.reduce((n, x) => n + x.noten.length / 4, 0)} Noten, ${s.spuren.reduce((n, x) => n + (x.fahrten?.length ?? 0), 0)} Fahrten: ${(t.length / 1024).toFixed(0)} KB, gepackt ${(gzipSync(t, { level: 9 }).length / 1024).toFixed(0)} KB`);
  }
}
