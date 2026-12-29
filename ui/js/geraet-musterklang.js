// Was der Knopf zeigt und wohin er schreibt. Trägt das Projekt einen Klang je Muster (`extensions.musterKlang` mit
// mindestens einem Muster — wie `musterklang::aktiv` der Engine), gehört jedes Gerätefenster dem bearbeiteten Muster
// (Ort des Studios, `selectedPatternId`): Es zeigt dessen Werte, Pegel und Presetherkunft, und jede Tat
// `geraetWerte`/`geraetPreset` geht mit `muster` hinaus.

/** Taten, die je Muster gelten können. */
const MUSTER_TATEN = new Set(['geraetWerte', 'geraetPreset']);

import { fxAus } from './effekt-fahrt.js';
/** Die Namen einer Pegelbahn, wie die Engine sie an den Stimmenpegel bindet (`planung::binde_automation`). */
export const PEGELBAHNEN = Object.freeze(['linearGain', 'linear_gain', 'gain']);

/**
 * Die Musterbahnen im Muster `musterId`, die den Regler `kennung` einer der Spuren `spurIds` führen — für `pegelDb`
 * die Pegelbahnen —, mit mindestens einem Punkt; `an` wählt eingeschaltete (Vorgabe) oder ausgeschaltete. Kennungen
 * in der Reihenfolge des Dokuments; ohne Muster keine. Grundlage von „Loslassen hält den Handwert“: Was der Zug hier
 * findet, schaltet seine Tat mit dem Wert aus.
 */
export function bahnenImMuster(projekt, spurIds, kennung, musterId, an = true) {
  if (!musterId || !projekt?.automation?.length || !spurIds?.length) return [];
  const ids = new Set((projekt.patterns ?? []).find((m) => m.id === musterId)?.automationIds ?? []);
  if (!ids.size) return [];
  const spuren = new Set(spurIds);
  const fx = fxAus(kennung);
  const passt = fx ? (p) => p === fx.feld : kennung === 'pegelDb' ? (p) => PEGELBAHNEN.includes(p) : (p) => p === kennung;
  return projekt.automation
    .filter((b) => ids.has(b.id) && spuren.has(b.targetId) && (fx ? b.effectId === fx.effektId : !b.effectId) && (b.enabled !== false) === an
      && (b.points?.length ?? 0) > 0 && passt(b.parameter))
    .map((b) => b.id);
}

/**
 * Die Vorwegnahme von `fahrtenAus`: diese Bahnen aus, sonst nichts — eine neue Fassung, nichts an Ort und Stelle; ist
 * nichts zu tun, dasselbe Projekt.
 */
export function bahnenAusLokal(ids) {
  const aus = new Set(ids ?? []);
  return (p) => {
    if (!aus.size || !p?.automation?.some((b) => aus.has(b.id) && b.enabled !== false)) return p;
    return { ...p, automation: p.automation.map((b) => (aus.has(b.id) && b.enabled !== false ? { ...b, enabled: false } : b)) };
  };
}

/**
 * Die Vorwegnahme von `fahrtenAn`: diese Bahnen wieder an, sonst nichts — das Gegenstück zu `bahnenAusLokal`, eine
 * neue Fassung; ist nichts zu tun, dasselbe Projekt.
 */
export function bahnenAnLokal(ids) {
  const an = new Set(ids ?? []);
  return (p) => {
    if (!an.size || !p?.automation?.some((b) => an.has(b.id) && b.enabled === false)) return p;
    return { ...p, automation: p.automation.map((b) => (an.has(b.id) && b.enabled === false ? { ...b, enabled: true } : b)) };
  };
}

/**
 * Eine Tat `geraetWerte`, die allein Fahrten wieder einschaltet? Sie schreibt keinen Wert, also auch keinen Klang je
 * Muster.
 */
export function nurFahrtenAn(rumpf) {
  return rumpf?.tat === 'geraetWerte' && Array.isArray(rumpf.fahrtenAn) && rumpf.fahrtenAn.length > 0
    && !rumpf.werte && !rumpf.pegelDb && !rumpf.fahrtenAus;
}

/** Der Klang des Musters `musterId`, wenn das Projekt ihm einen eigenen gibt; sonst null. */
export function eigenerKlang(projekt, musterId) {
  if (!musterId) return null;
  const k = projekt?.extensions?.musterKlang?.muster?.[musterId];
  return k && typeof k === 'object' ? k : null;
}

/**
 * Gibt dem Muster `musterId` den eigenen Klang `klang` (als Kopie) oder nimmt ihm seinen (`null`: Es spielt den
 * gemeinsamen). Dieselbe Regel wie `musterklang::klang_kopieren` der Engine, für die Kopie und die Musterbank des
 * Studios. Schreibt in den übergebenen Entwurf; ein leerer Teilbaum verschwindet, und wo nichts zu tun ist, bleibt das
 * Dokument, wie es ist.
 */
export function musterKlangSetzen(entwurf, musterId, klang) {
  const alt = entwurf.extensions?.musterKlang;
  if (!klang && !alt?.muster?.[musterId]) return;
  const { version = 1, muster: eintraege = {}, ...fremd } = alt ?? {};
  const { [musterId]: _weg, ...andere } = eintraege;
  const muster = klang ? { ...andere, [musterId]: structuredClone(klang) } : andere;
  entwurf.extensions ??= {};
  if (Object.keys(muster).length || Object.keys(fremd).length) entwurf.extensions.musterKlang = { version, ...fremd, muster };
  else delete entwurf.extensions.musterKlang;
}

/** Trägt das Projekt einen Klang je Muster? Wie `musterklang::aktiv` der Engine: mindestens ein Muster im Teilbaum. */
export function traegtMusterKlang(projekt) {
  const m = projekt?.extensions?.musterKlang?.muster;
  return !!m && typeof m === 'object' && Object.keys(m).length > 0;
}

/** Die Nummer eines Musters des globalen Sequenzers, ab 1 wie am Pult (Platz in `patternIds`); sonst null. */
export function musterNummer(projekt, musterId) {
  const i = musterId ? projekt?.globalSequencer?.state?.patternIds?.indexOf(musterId) ?? -1 : -1;
  return i >= 0 ? i + 1 : null;
}

/**
 * Der Musterplatz eines Musters in der Liste seines Besitzers — globaler Sequenzer oder Deck —, ab 1 wie am Pult; 0, wenn
 * kein Besitzer es führt. Denselben Platz tragen Fahrten und Pegelpunkte seiner Bahnen in der Engine: Daran ruht beim
 * Loslassen genau die Bahn dieses Musters.
 */
export function musterPlatz(projekt, musterId) {
  if (!musterId) return 0;
  const muster = (projekt?.patterns ?? []).find((m) => m.id === musterId);
  const global = projekt?.globalSequencer;
  const besitzer = muster?.ownerId ?? null;
  const liste = besitzer && global?.id === besitzer
    ? global?.state?.patternIds
    : (projekt?.decks ?? []).find((d) => d?.id === besitzer)?.sequencer?.patternIds;
  const i = Array.isArray(liste) ? liste.indexOf(musterId) : -1;
  return i >= 0 ? i + 1 : 0;
}

/**
 * Die Sicht des Projekts im Muster `musterId`: Gerätespuren mit den Werten und dem Pegel des Eintrags, Geräte mit
 * dessen Presetherkunft. Ohne eigenen Klang das Projekt selbst (dasselbe Objekt). Nichts wird an Ort und Stelle
 * geändert.
 */
export function musterSicht(projekt, musterId) {
  const klang = eigenerKlang(projekt, musterId);
  if (!klang || !projekt?.tracks) return projekt;
  const geraete = klang.geraete ?? {};
  const jeSpur = new Map();
  for (const satz of Object.values(geraete)) {
    for (const [spur, s] of Object.entries(satz?.spuren ?? {})) jeSpur.set(spur, s);
  }
  const tracks = projekt.tracks.map((t) => {
    const s = jeSpur.get(t.id);
    if (!s) return t;
    const instrument = t.content?.instrument;
    const werte = s.werte && typeof s.werte === 'object' ? s.werte : null;
    return {
      ...t,
      content: werte && instrument
        ? { ...t.content, instrument: { ...instrument, parameters: { ...instrument.parameters, ...werte } } }
        : t.content,
      channel: Number.isFinite(s.pegelDb) ? { ...t.channel, gainDb: s.pegelDb } : t.channel,
    };
  });
  const liste = projekt.extensions?.beatgeraete?.liste;
  const extensions = liste
    ? { ...projekt.extensions, beatgeraete: { ...projekt.extensions.beatgeraete,
      liste: liste.map((g) => (geraete[g.id]?.preset ? { ...g, preset: geraete[g.id].preset } : g)) } }
    : projekt.extensions;
  return { ...projekt, tracks, extensions };
}

/**
 * Die lokale Vorwegnahme einer Tat `geraetWerte {muster}`: Werte und Pegel je Rolle in den Teilbaum des Musters, die
 * Presetherkunft dort als geändert (wie die Engine). Hat das Muster noch keinen eigenen Klang, entsteht sein Eintrag
 * hier mit den geänderten Werten; die Sicht legt ihn über den Grundklang wie die vollständige Kopie der Engine. Eine
 * neue Projektfassung, nichts an Ort und Stelle geändert; ohne Teilbaum das Projekt selbst.
 */
export function musterWerteLokal(geraet, musterId, { werte = {}, pegelDb = {} } = {}) {
  const spuren = Object.fromEntries((geraet?.rollen ?? []).filter((r) => r.spur).map((r) => [r.rolle, r.spur]));
  return (p) => {
    if (!musterId || !traegtMusterKlang(p)) return p;
    const klang = eigenerKlang(p, musterId) ?? { geraete: {} };
    const satz = klang.geraete?.[geraet.id] ?? {};
    const neueSpuren = { ...(satz.spuren ?? {}) };
    for (const [rolle, w] of Object.entries(werte)) {
      const spur = spuren[rolle];
      if (!spur) continue;
      const alt = neueSpuren[spur] ?? {};
      neueSpuren[spur] = { ...alt, werte: { ...(alt.werte ?? {}), ...w } };
    }
    for (const [rolle, db] of Object.entries(pegelDb)) {
      const spur = spuren[rolle];
      if (!spur) continue;
      neueSpuren[spur] = { ...(neueSpuren[spur] ?? {}), pegelDb: db };
    }
    const neuerSatz = { ...satz, spuren: neueSpuren };
    // Ein Satz, den erst diese Tat anlegt, übernimmt wie in der Engine die Herkunft des Grundklangs.
    const herkunft = satz.preset ?? (klang.geraete?.[geraet.id] ? null : geraet.preset ?? null);
    if (herkunft) neuerSatz.preset = { ...herkunft, geaendert: true };
    const mk = p.extensions.musterKlang;
    return {
      ...p,
      extensions: {
        ...p.extensions,
        musterKlang: { ...mk, muster: { ...mk.muster, [musterId]: { ...klang, geraete: { ...(klang.geraete ?? {}), [geraet.id]: neuerSatz } } } },
      },
    };
  };
}

/**
 * Wo der Klang eines Gerätefensters gerade steht, für Kopf, Hinweis und Live-Werte.
 * `bearbeitet` ist die Kennung des bearbeiteten Musters, `klingend` `{ spielt, musterId }` aus dem Ort des Studios
 * (`spielt`: Die Zeitlinie dieses Projekts läuft; `musterId`: das klingende Muster, null, wenn es nicht feststeht).
 * Zurück: `{ art: 'grund'|'muster', nr, eigen, live, klingtNr }` — `live` sagt, ob ein Live-Wert jetzt im bearbeiteten
 * Muster klingt; `klingtNr` nennt das andere Muster, das klingt (sonst null).
 */
export function klangLage(projekt, bearbeitet, klingend = null) {
  if (!traegtMusterKlang(projekt)) return { art: 'grund', nr: null, eigen: false, live: true, klingtNr: null };
  const spielt = !!klingend?.spielt;
  const hier = spielt && !!bearbeitet && klingend?.musterId === bearbeitet;
  return {
    art: 'muster',
    nr: musterNummer(projekt, bearbeitet),
    eigen: !!eigenerKlang(projekt, bearbeitet),
    live: !spielt || hier,
    klingtNr: spielt && !hier ? musterNummer(projekt, klingend?.musterId) : null,
  };
}

/**
 * Die Hülle um einen Schreibweg (`seq-schreibweg.js`) für die Gerätefenster und den Inspektor. `musterVon(projekt)`
 * nennt das bearbeitete Muster (der Ort des Studios), `klingtVon()` `{ spielt, musterId }` (fehlt er, gilt der
 * Live-Wert immer). Ohne Schreibweg null.
 */
export function musterSchreibweg(schreibweg, musterVon, klingtVon = null) {
  if (!schreibweg) return null;
  let letzt = { roh: undefined, id: undefined, sicht: undefined };
  const muster = (p) => {
    try { return musterVon?.(p) ?? null; } catch { return null; }
  };
  const klingt = () => {
    try { return klingtVon?.() ?? null; } catch { return null; }
  };
  const eigeneAbos = new Set();
  return {
    ...schreibweg,
    projekt() {
      const roh = schreibweg.projekt?.();
      const id = muster(roh);
      if (roh !== letzt.roh || id !== letzt.id) letzt = { roh, id, sicht: musterSicht(roh, id) };
      return letzt.sicht;
    },
    /** Die Kennung des bearbeiteten Musters (der Zug merkt sie sich bei seinem Beginn). */
    musterId() { return muster(schreibweg.projekt?.()); },
    /** Trägt das Projekt einen Klang je Muster? Dann schreibt jede Gerätetat in ein Muster. */
    musterKlangAktiv() { return traegtMusterKlang(schreibweg.projekt?.()); },
    /** Klingt ein Live-Wert jetzt im Muster `id` (Vorgabe: das bearbeitete)? */
    liveErlaubt(id = undefined) {
      const roh = schreibweg.projekt?.();
      return klangLage(roh, id === undefined ? muster(roh) : id, klingt()).live;
    },
    /** `klangLage` des bearbeiteten Musters für Kopf und Hinweis. */
    lage() {
      const roh = schreibweg.projekt?.();
      return klangLage(roh, muster(roh), klingt());
    },
    /** Hört auf den Schreibweg und auf `melde()` dieser Hülle (Musterwahl: neu lesen). */
    abonniere(fn) {
      const ab = schreibweg.abonniere?.(fn);
      eigeneAbos.add(fn);
      return () => { ab?.(); eigeneAbos.delete(fn); };
    },
    /** Sagt allen Zuhörern, dass sich die Sicht geändert hat (anderes bearbeitetes Muster). */
    melde(grund = 'muster') {
      for (const fn of [...eigeneAbos]) { try { fn(grund, { stand: schreibweg.zustand?.() ?? null }); } catch { /* weiter */ } }
    },
    tat(rumpf, lokal = null) {
      const roh = schreibweg.projekt?.();
      // Eine Fahrt wieder ein: kein Wert, also kein Eintrag im Klang des Musters — die Tat geht wie sie ist, mit ihrer
      // eigenen Vorwegnahme (die Bahnen nennen ihr Muster selbst).
      if (nurFahrtenAn(rumpf)) return schreibweg.tat(rumpf, lokal);
      if (!rumpf || !MUSTER_TATEN.has(rumpf.tat) || !traegtMusterKlang(roh)) {
        // Ohne Teilbaum gibt es kein Muster zu nennen: Ein mitgebrachtes `muster` legte sonst einen an.
        if (rumpf?.muster && MUSTER_TATEN.has(rumpf.tat) && !traegtMusterKlang(roh)) {
          const { muster: _weg, ...ohne } = rumpf;
          return schreibweg.tat(ohne, lokal);
        }
        return schreibweg.tat(rumpf, lokal);
      }
      const id = rumpf.muster ?? muster(roh);
      if (!id) return schreibweg.tat(rumpf, lokal);
      const geraet = roh?.extensions?.beatgeraete?.liste?.find((g) => g.id === rumpf.geraet) ?? null;
      const mitMuster = { ...rumpf, muster: id };
      // Ein Preset hat keine Vorwegnahme (die Werte kommen aus dem Katalog der Engine); Werte gehen in den Teilbaum,
      // und eine Fahrt, die die Hand überstimmt hat, geht mit aus.
      const werteVorweg = rumpf.tat === 'geraetWerte' && geraet ? musterWerteLokal(geraet, id, rumpf) : null;
      const aus = werteVorweg && rumpf.fahrtenAus?.length ? bahnenAusLokal(rumpf.fahrtenAus) : null;
      const vorweg = aus ? (p) => aus(werteVorweg(p)) : werteVorweg;
      return schreibweg.tat(mitMuster, lokal ? vorweg : null);
    },
  };
}
