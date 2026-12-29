// Ein Klang auf Probe: Er klingt sofort auf seiner Spur, mitten im Beat. Geschrieben wird dabei nichts.
import { werkPreset } from './geraet-katalog.js';
import { abgriffVonSpur, adresseVonSpur, liveBefehle, rolleZuSpur, spurVon } from './geraet-regler.js';
import { wertVon } from './klang-liste.js';
import { getEnginePalette, presetCommand, soundCommands } from './klangpalette.js';
import { KLANG_REGLER, neueId, seqKlang, seqMaskBit, seqVoiceSend, stimmwahl } from './protocol.js';

/** So oft hält ein Befehl die Frist der Hand wach (die Engine zählt acht Sekunden). */
const HALTEN_MS = 4000;
/** Nach einer Änderung am Projekt setzt die Engine den gespeicherten Klang neu, sobald ihr Plan steht. Dann gilt die Probe
 * wieder: einmal gleich danach, einmal für große Projekte. */
const ERNEUT_MS = [250, 1000];
const EINZELN = new Set(['pegelDb', 'raum']);
const gleich = (a, b) => a === b || (Number.isFinite(a) && Number.isFinite(b) && Math.abs(a - b) <= 1e-6 * Math.max(1, Math.abs(a), Math.abs(b)));

// ── Stände eines Geräts: Spur → Kennung → Wert, dazu `pegelDb` und `raum` ──

const reglerDer = (katalog, art, rolle) => {
  const klangart = art?.rollen?.find((r) => r.rolle === rolle)?.klangart;
  return katalog?.klangarten?.find((k) => k.name === klangart)?.parameter ?? [];
};

/** Was das Projekt für die Spuren des Geräts gespeichert hat. */
export function gespeicherterStand(projekt, katalog, geraet) {
  const art = katalog?.geraetearten?.find((a) => a.art === geraet?.art), stand = new Map();
  for (const [rolle, id] of Object.entries(rolleZuSpur(geraet))) {
    const spur = spurVon(projekt, id);
    if (!spur) continue;
    const werte = new Map(reglerDer(katalog, art, rolle).map((p) => [p.id, spur.content?.instrument?.parameters?.[p.id] ?? p.vorgabe]));
    werte.set('pegelDb', spur.channel?.gainDb ?? 0);
    werte.set('raum', spur.channel?.effectSend ?? 0);
    stand.set(id, werte);
  }
  return stand;
}

/** Ein Preset ohne Raum lässt den Send, wie er ist. */
export function presetStand(gespeichert, katalog, geraet, preset) {
  const art = katalog?.geraetearten?.find((a) => a.art === geraet?.art), stand = new Map();
  for (const [rolle, id] of Object.entries(rolleZuSpur(geraet))) {
    const vorher = gespeichert.get(id);
    if (!vorher) continue;
    const werte = new Map([...vorher.keys()].map((k) => [k, EINZELN.has(k) ? vorher.get(k) : wertVon(katalog, art, preset, rolle, k)]));
    werte.set('pegelDb', preset?.pegelDb?.[rolle] ?? 0);
    if (Number.isFinite(preset?.raum)) werte.set('raum', preset.raum);
    stand.set(id, werte);
  }
  return stand;
}

/** Was hinausgehen muss, damit aus `von` `nach` wird: `[{ spur, kennung, wert }]`. */
export function unterschied(von, nach) {
  const aus = [];
  for (const [spur, werte] of nach) {
    for (const [kennung, wert] of werte) if (wert !== undefined && !gleich(von.get(spur)?.get(kennung), wert)) aus.push({ spur, kennung, wert });
  }
  return aus;
}

function befehle(projekt, liste, griff = undefined) {
  return liste.flatMap(({ spur, kennung, wert }) => {
    if (kennung !== 'raum') return liveBefehle(projekt, [spur], kennung, wert, kennung === 'pegelDb' ? undefined : griff);
    const a = adresseVonSpur(projekt, spur);
    return a ? [{ ...seqVoiceSend(neueId(), a.stimme, wert), seqDeck: a.seqDeck }] : [];
  });
}

// ── Stand einer einfachen Spur, wie der Bericht ihn nennt ──

/** Klang, Regler, Preset und Pegel der Stimme; null, solange der Bericht sie nicht kennt oder ein Sample auf ihr liegt. */
export function einfacherStand(seq, nr) {
  const klang = seq?.klaenge?.[nr];
  if (!klang || seqMaskBit(seq, 'clips', nr)) return null;
  return { klang, werte: [...(seq.klangWerte?.[nr] ?? [])], preset: seq.presets?.[nr] ?? null, pegelDb: seq.kanalzug?.seqStimmeGainDb?.[nr] ?? 0 };
}

const pegelBefehl = (nr, gainDb) => ({ type: 'seqStimmeGain', id: neueId(), stimme: stimmwahl(nr), gainDb });

/** Legt einen einfachen Klang auf. `pegelDb` ist der Pegel, der danach gilt: Ein Preset bringt seinen mit, sonst der alte. */
export function einfachAuf(e, nr, vorher, tafel = getEnginePalette()) {
  const id = e.wert.startsWith('preset:') ? e.wert.slice(7) : null, preset = id === null ? null : tafel.find((p) => p.id === id);
  if (preset) return { befehle: [presetCommand(id, nr, neueId)], pegelDb: preset.ausgangspegelDb ?? vorher.pegelDb };
  return { befehle: soundCommands(e.wert, nr, neueId), pegelDb: vorher.pegelDb };
}

export function einfachZurueck(vorher, nr, tafel = getEnginePalette()) {
  const preset = vorher.preset === null ? null : tafel.find((p) => p.id === vorher.preset);
  const regler = KLANG_REGLER[vorher.klang] ?? [];
  const passt = preset?.klang === vorher.klang && regler.every((r) => gleich(preset.parameter?.find((w) => w.param === r.wert)?.wert, vorher.werte[r.platz]));
  if (passt) return { befehle: [presetCommand(preset.id, nr, neueId)], pegelDb: preset.ausgangspegelDb };
  const werte = regler.filter((r) => Number.isFinite(vorher.werte[r.platz])).map((r) => ({ param: r.wert, wert: vorher.werte[r.platz] }));
  return { befehle: [seqKlang(neueId(), nr, vorher.klang, werte)], pegelDb: null };
}

// ── Der Ablauf ──

/**
 * @param {{ sende: Function, projekt: () => object|null, katalog: () => object|null, sequenzer: () => object|null, adresse: () => string,
 *   presetLive: Function, musterKlang?: () => boolean, schuetze?: (nummern: number[]) => void, jetzt?: () => number }} o
 *   `sequenzer` ist der Bericht des bearbeiteten Sequenzers, `presetLive` der Weg des Gerätefensters, `musterKlang` sagt, ob das Projekt einen Klang je Muster trägt,
 *   `schuetze` nennt die Spuren, deren Klang und Raum ein Sichern jetzt nicht aus der Engine übernehmen darf
 */
export function ruesteVorhoeren({ sende, projekt, katalog, sequenzer, adresse, presetLive, musterKlang = () => false, schuetze = () => {}, jetzt = () => performance.now() }) {
  let probe = null;
  const deck = () => { const a = adresse(); return !a || a === 'global' ? null : a; };
  const schicke = (liste) => { for (const b of liste) sende(Object.hasOwn(b, 'seqDeck') ? b : { ...b, seqDeck: deck() }); };
  const geraetJetzt = (id) => projekt()?.extensions?.beatgeraete?.liste?.find((g) => g.id === id) ?? null;

  /** Regler, die vom gespeicherten Satz abweichen, als losgelassene Hand: So übersteht die Probe die Musterkante. */
  function halte(alle) {
    if (probe?.art !== 'geraet' || !musterKlang()) return;
    const weicht = unterschied(probe.vorher, probe.traegt).filter((u) => u.kennung !== 'raum');
    schicke(befehle(projekt(), alle ? weicht : weicht.filter((u) => u.kennung !== 'pegelDb').slice(0, 1), false));
    probe.gehalten = jetzt();
  }
  function legeGeraet(e, geraet, traegt) {
    const p = projekt();
    presetLive(sende, p, geraet, e.kennung);
    const danach = presetStand(traegt, katalog(), geraet, { ...e.preset, raum: null });
    schicke(befehle(p, unterschied(danach, probe.traegt)));
    halte(true);
  }

  const vorhoeren = {
    /** Der Klang auf Probe und seine Spur. */
    id: () => probe?.id ?? null,
    nr: () => probe?.nr ?? -1,
    /** Was auf der Spur gespeichert ist, während die Engine den geprobten Klang meldet (nur bei einfachen Klängen nötig). */
    liegt: () => probe?.liegt ?? null,

    /**
     * Legt einen Klang auf Probe auf die Spur; ein anderer, der dort geprobt wird, macht ihm Platz.
     * @param {object} e Eintrag der Klangliste
     * @param {number} nr Spur ab 0
     * @param {object|null} geraet das Gerät der Spur
     * @param {string|null} liegt die Kennung des gespeicherten Klangs
     * @returns {boolean} ob er jetzt klingt
     */
    beginne(e, nr, geraet, liegt = null) {
      if (probe && (probe.nr !== nr || probe.geraet !== (geraet?.id ?? null))) vorhoeren.zurueck();
      if (geraet) {
        if (e.quelle !== 'werk' || !e.preset || e.art !== geraet.art) return false;
        const p = projekt(), vorher = gespeicherterStand(p, katalog(), geraet), traegt = probe?.traegt ?? vorher;
        if (!vorher.size) return false;
        probe = { art: 'geraet', id: e.id, e, nr, geraet: geraet.id, liegt, vorher, traegt: presetStand(vorher, katalog(), geraet, e.preset), projekt: p, gehalten: 0, erneut: [] };
        schuetze([...vorher.keys()].map((id) => abgriffVonSpur(p, id)?.stimme).filter(Number.isInteger));
        legeGeraet(e, geraet, traegt);
        return true;
      }
      if (e.quelle !== 'einfach') return false;
      const vorher = probe?.vorher ?? einfacherStand(sequenzer(), nr);
      if (!vorher) return false;
      const neu = einfachAuf(e, nr, vorher), pegel = probe?.pegelDb ?? vorher.pegelDb;
      if (!neu.befehle.length) return false;
      schuetze([nr]);
      schicke(neu.befehle);
      if (!neu.befehle.some((b) => b.type === 'seqPreset') && !gleich(pegel, neu.pegelDb)) schicke([pegelBefehl(nr, neu.pegelDb)]);
      probe = { art: 'einfach', id: e.id, e, nr, geraet: null, liegt: probe?.liegt ?? liegt, vorher, pegelDb: neu.pegelDb };
      return true;
    },

    /** Der geprobte Klang bleibt; gespeichert wird er vom Aufrufer. */
    behalte() {
      probe = null;
      schuetze([]);
    },

    /** Alles wieder, wie es gespeichert ist. */
    zurueck() {
      const p = probe;
      if (!p) return false;
      probe = null;
      if (p.art === 'einfach') {
        const { befehle: liste, pegelDb } = einfachZurueck(p.vorher, p.nr);
        schicke(liste);
        if (!gleich(pegelDb ?? p.pegelDb, p.vorher.pegelDb)) schicke([pegelBefehl(p.nr, p.vorher.pegelDb)]);
      } else {
        const doc = projekt(), geraet = geraetJetzt(p.geraet);
        const art = katalog()?.geraetearten?.find((a) => a.art === geraet?.art);
        const alt = geraet?.preset?.quelle === 'werk' ? werkPreset(art, geraet.preset.kennung) : null;
        let von = p.traegt;
        // Kommt der gespeicherte Klang von einem Werkspreset, trägt ein Befehl das meiste; einzeln folgt, was die Hand daran geändert hat.
        if (alt && presetLive(sende, doc, geraet, alt.kennung)) von = presetStand(p.traegt, katalog(), geraet, { ...alt, raum: null });
        if (geraet) schicke(befehle(doc, unterschied(von, p.vorher)));
      }
      schuetze([]);
      return true;
    },

    /** Je Statusbericht: hält die Probe über Musterkanten und legt sie nach einer Änderung am Projekt wieder auf. */
    takt() {
      if (probe?.art !== 'geraet') return;
      const p = projekt(), zeit = jetzt();
      if (p !== probe.projekt) {
        const geraet = geraetJetzt(probe.geraet), vorher = gespeicherterStand(p, katalog(), geraet);
        if (!geraet || !vorher.size) { vorhoeren.behalte(); return; }
        Object.assign(probe, { projekt: p, vorher, traegt: presetStand(vorher, katalog(), geraet, probe.e.preset), erneut: ERNEUT_MS.map((ms) => zeit + ms) });
      }
      if (probe.erneut.length && zeit >= probe.erneut[0]) {
        probe.erneut.shift();
        legeGeraet(probe.e, geraetJetzt(probe.geraet), probe.vorher);
      } else if (zeit - probe.gehalten > HALTEN_MS) halte(false);
    },
  };
  return vorhoeren;
}
