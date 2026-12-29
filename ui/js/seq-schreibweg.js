/**
 * Die eine Schreibschlange des Studios für Noten und Bearbeitungstaten.
 *
 * Rack, Piano Roll, Gerätefenster und Inspektor schreiben nur hierüber. Ein Griff steht sofort in der Sicht (bestätigt
 * ⊕ unterwegs ⊕ ausstehend), gesendet wird im Hintergrund, eine Anfrage zur Zeit, und nichts sperrt die Fläche.
 */
import { zeitBeats } from './schnitt-ebenen-modell.js';
import { notenAusRolle } from './piano-roll-quelle.js';
import { schleifenFuellen } from './fahrt-schleife.js';

const text = note => note === undefined || note === null ? null : JSON.stringify(note);

/** Was eine fremde Sitzung geändert hat, je Art des Loses. */
const KONFLIKT_SATZ = Object.freeze({
  noten: 'Note von einer anderen Sitzung geändert',
  geraet: 'Gerätewert von einer anderen Sitzung geändert',
  tat: 'Von einer anderen Sitzung geändert',
});
const losartVon = los => los.art !== 'tat' ? 'noten' : String(los.rumpf?.tat ?? '').startsWith('geraet') ? 'geraet' : 'tat';

/**
 * Taten, die nur Werte ändern: Die Engine wendet sie über den Folger an (`GeraetSatz`, gleich ob die Zeitlinie
 * folgt), eine Neuplanung brächte nichts.
 */
export const WERTE_TATEN = Object.freeze(new Set(['geraetWerte', 'geraetPreset', 'geraetMaterial', 'seqMix']));
/** Taten, die ein Neuladen überleben: Regler von Geräten und Mixer. */
const TAGEBUCH_TATEN = new Set(['geraetWerte', 'seqMix']);
const nurWerte = los => los.art === 'tat' && WERTE_TATEN.has(los.rumpf?.tat);
/**
 * Eine Werte-Tat, die eine Fahrt ausschaltet oder wieder einschaltet, geht ohne Neulesen wie jede Werte-Tat, ändert
 * aber den Plan: Ohne `folgen` aktiviert der Schreibweg danach neu (die Engine tut es mit `folgen`).
 */
const schaltetBahnen = los => los.art === 'tat'
  && ['fahrtenAus', 'fahrtenAn'].some(feld => Array.isArray(los.rumpf?.[feld]) && los.rumpf[feld].length > 0);
/**
 * Taten, die nur Klang ändern, nie Noten, Musterlängen oder Kette: Nach ihrer Quittung gilt die laufende Zeitlinie für
 * die neue Revision weiter.
 */
export const KLANG_TATEN = Object.freeze(new Set(['geraetWerte', 'geraetPreset', 'geraetMaterial', 'musterKlang', 'seqMix']));
const nurKlang = los => los.art === 'tat' && KLANG_TATEN.has(los.rumpf?.tat);

/**
 * Der bestätigte Stand nach einer Tat `geraetPreset`, gerechnet aus ihrer Quittung: Die Engine nennt in `werte` und
 * `pegelDb` je Rolle alles, was sie geschrieben hat (`preset_setzen`, mit `muster` `preset_im_muster`,
 * `engine/src/projekt/geraete.rs` und `geraete/musterklang.rs`) — die ganze Reglertafel jeder Rolle mit Spur und ihren
 * Pegel, dazu die neue Herkunft `{quelle, kennung, geaendert: false}`. Ohne `muster` stehen Werte und Pegel an den
 * Spuren und die Herkunft am Gerät; mit `muster` ersetzt ein neuer Satz des Geräts den alten in diesem Muster, Spuren
 * und Grundklang bleiben. Vor der Quittung (`daten` fehlt) gibt es keine Vorwegnahme: Die Sicht bleibt, bis die Engine
 * geantwortet hat.
 */
export function presetAusAntwort(rumpf) {
  const lokal = (p, daten) => {
    if (!daten) return p;
    if (!daten.werte || typeof daten.werte !== 'object' || !daten.pegelDb || typeof daten.pegelDb !== 'object') return null;
    const muster = rumpf?.muster ?? null;
    if ((daten.muster ?? null) !== muster) return null;
    const liste = p?.extensions?.beatgeraete?.liste;
    const geraet = Array.isArray(liste) ? liste.find(g => g?.id === rumpf?.geraet) : null;
    if (!geraet || !Array.isArray(p.tracks)) return null;
    const spurVon = Object.fromEntries((geraet.rollen ?? []).filter(r => r?.spur).map(r => [r.rolle, r.spur]));
    const jeSpur = new Map();
    for (const [rolle, w] of Object.entries(daten.werte)) {
      const spur = spurVon[rolle];
      if (!spur || !w || typeof w !== 'object') return null;
      jeSpur.set(spur, {werte: w});
    }
    for (const [rolle, db] of Object.entries(daten.pegelDb)) {
      const spur = spurVon[rolle];
      if (!spur || !Number.isFinite(db)) return null;
      jeSpur.set(spur, {...(jeSpur.get(spur) ?? {}), pegelDb: db});
    }
    const herkunft = {quelle: rumpf?.quelle ?? 'werk', kennung: rumpf?.kennung, geaendert: false};
    if (muster) {
      const mk = p.extensions?.musterKlang;
      if (!mk?.muster || typeof mk.muster !== 'object' || !p.patterns?.some(m => m?.id === muster)) return null;
      const spuren = {};
      for (const [spur, s] of jeSpur) {
        if (!p.tracks.some(t => t.id === spur)) return null;
        spuren[spur] = s;
      }
      const klang = mk.muster[muster] ?? {geraete: {}};
      return {...p, extensions: {...p.extensions, musterKlang: {...mk, muster: {...mk.muster,
        [muster]: {...klang, geraete: {...(klang.geraete ?? {}), [geraet.id]: {preset: herkunft, spuren}}}}}}};
    }
    let gefunden = 0;
    const tracks = p.tracks.map(t => {
      const neu = jeSpur.get(t.id);
      if (!neu) return t;
      gefunden++;
      const instrument = t.content?.instrument;
      if (neu.werte && !instrument) { gefunden = -Infinity; return t; }
      return {...t,
        content: neu.werte ? {...t.content, instrument: {...instrument, parameters: {...instrument.parameters, ...neu.werte}}} : t.content,
        channel: neu.pegelDb !== undefined ? {...t.channel, gainDb: neu.pegelDb} : t.channel};
    });
    if (gefunden !== jeSpur.size) return null;
    return {...p, tracks, extensions: {...p.extensions, beatgeraete: {...p.extensions.beatgeraete,
      liste: liste.map(g => (g?.id === geraet.id ? {...g, preset: herkunft} : g))}}};
  };
  lokal.ausAntwort = true;
  return lokal;
}

/** Wendet eine Teiländerung so an wie die Engine (`projekt/noten.rs`, `aendern`): Eine Note in `setzen` ersetzt die
 * mit ihrer Kennung an deren Platz oder kommt ans Ende, `weg` entfernt; alle übrigen bleiben, wie und wo sie sind.
 * Nur so ist die lokale Sicht nach der Quittung bytegleich mit dem, was die Engine geschrieben hat. */
export function notenTeilAnwenden(noten, {weg = [], setzen = []} = {}) {
  if (!weg.length && !setzen.length) return noten;
  const platz = new Map(noten.map((n, i) => [n.id, i]));
  const neu = noten.slice(), dazu = [];
  for (const note of setzen) {
    const i = platz.get(note.id);
    if (i === undefined) dazu.push(note); else neu[i] = note;
  }
  const wegMenge = new Set(weg);
  const bleibt = wegMenge.size ? neu.filter(n => !wegMenge.has(n.id)) : neu;
  return dazu.length ? bleibt.concat(dazu) : bleibt;
}

/** Vergleich nach Notenkennung. Gleiche Noten (Text gleich) erscheinen in keiner der beiden Listen. */
export function notenVergleich(basis, liste) {
  const alt = new Map(basis.map(n => [n.id, n]));
  const da = new Set(), setzen = [];
  for (const note of liste) {
    da.add(note.id);
    const vorher = alt.get(note.id);
    if (vorher !== note && text(vorher) !== text(note)) setzen.push(note);
  }
  return {weg: basis.filter(n => !da.has(n.id)).map(n => n.id), setzen};
}

/**
 * Dasselbe für eine Rolle aus `rolleAusMuster`: Eine Note, deren Bildschirmwerte noch ihrem Original entsprechen,
 * wird nicht serialisiert und nicht verglichen. Bei Tausenden Noten ist das der Unterschied zwischen einem Griff
 * im Bild und einem Hänger.
 */
export function notenTeilAusRolle(rolle, basis) {
  // Unverändert ist nur, was am Bildschirm seinem `original` gleicht und dessen `original` genau so in der Basis steht:
  // Ein neuer Rasterton des Racks bringt schon eines mit (`seqSchrittSetzen`), und die Leinwand-Rolle trägt darin die
  // bereits geänderte Note (`rolleMitAenderung`).
  const alt = new Map(basis.map(n => [n.id, n])), da = new Set(), geaendert = [];
  for (const n of rolle.noten) {
    da.add(n.id);
    const o = n.original, vorher = alt.get(n.id);
    if (o && vorher && n.pitch === o.pitch && n.velocity === o.velocity && (n.trackId ?? o.trackId) === o.trackId
        && n.schritt === zeitBeats(o.start, rolle.ppq) * 4 && n.dauer === zeitBeats(o.duration, rolle.ppq) * 4
        && (o === vorher || text(o) === text(vorher))) continue;
    geaendert.push(n);
  }
  const setzen = geaendert.length ? notenAusRolle({...rolle, noten: geaendert}) : [];
  return {weg: basis.filter(n => !da.has(n.id)).map(n => n.id), setzen};
}

/**
 * `aktivieren()` plant die Zeitlinie neu (der Rückfall ohne `folgen`), `folgt()` sagt, ob die Engine das selbst tut. `klangTatBestaetigt` hört
 * nach jeder quittierten Klang-Tat (`KLANG_TATEN`) die Revision davor und danach. Ist die Engine gerade belegt, wiederholt der Projektclient
 * die Anfrage selbst; hier bleibt das Los so lange vorn.
 */
export function erstelleSchreibweg({client, aktivieren = null, folgt = () => false, klangTatBestaetigt = null, lesbar = null,
  kennung = () => `seq-note:${globalThis.crypto?.randomUUID?.() ?? `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`}`} = {}) {
  /** Lose in Sendereihenfolge. Ein Notenlos: `{art:'noten', ziel, weg:Set, setzen:Map, basis:Map, offen}`;
   * eine Tat: `{art:'tat', rumpf, lokal, offen}`. Unterwegs ist höchstens das erste. */
  let stapel = [];
  let stand = 'gesichert', satz = '', version = 0, fremdBekannt = false, zerstoert = false;
  let verworfenSeitLeer = 0, geschriebenSeitLeer = false, strukturSeitLeer = false;
  let fehlerSeitLeer = null;
  let aktivUnterwegs = false, aktivNochmal = false;
  const abos = new Set();
  const melde = (grund, extra = {}) => { for (const fn of abos) { try { fn(grund, {stand, satz, ...extra}); } catch { /* Ein Zuhörer bricht die Schlange nicht. */ } } };
  const bestaetigtNoten = musterId => client.roh()?.projekt?.patterns?.find(m => m.id === musterId)?.notes ?? [];

  let merkStand = null, merkVersion = -1, merkProjekt = null;
  function projekt() {
    const s = client.roh();
    if (!s?.projekt) return null;
    if (!stapel.length) return s.projekt;
    if (merkStand === s && merkVersion === version) return merkProjekt;
    let p = s.projekt;
    for (const los of stapel) {
      if (los.art === 'tat') { if (los.lokal) p = los.lokal(p) ?? p; continue; }
      p = {...p, patterns: p.patterns.map(m => m.id === los.ziel.muster
        ? {...m, notes: notenTeilAnwenden(m.notes, {weg: [...los.weg], setzen: [...los.setzen.values()]})} : m)};
    }
    merkStand = s; merkVersion = version; merkProjekt = p;
    return p;
  }
  const noten = musterId => projekt()?.patterns?.find(m => m.id === musterId)?.notes ?? [];

  function neuesLos(werte) {
    const los = {...werte, offen: true};
    stapel.push(los);
    // Reißt die Verbindung kurz ab, weist die Reihe alles Wartende ab (neue Epoche, `nacheinander`), bevor `senden`
    // läuft. Der Griff steht dann noch in der Sicht.
    const einreihen = () => client.reihe(() => senden(los)).catch(e => {
      if (zerstoert || !los.offen || !stapel.includes(los)) throw e;
      fremdBekannt = true;
      return einreihen();
    });
    los.auftrag = einreihen();
    // Ein anderer Auftrag hinter diesem (Musterwechsel, Rückgängig, Klang) versiegelt es.
    los.marke = client.auftraege();
    // Wer nicht auf die Quittung wartet, bekommt keine unbehandelte Absage; die Schlange meldet sie selbst.
    los.auftrag.catch(() => {});
    return los;
  }

  /**
   * `laengeTicks`: So lang muss das Muster für diese Noten sein. Ist es kürzer, wächst es im selben Rückgängig-Schritt; was andere
   * Spuren darin haben, bleibt, wo es ist, und die neuen Takte sind für sie leer. Was schwingt, schwingt weiter.
   */
  function aendereNoten({ziel, weg = [], setzen = [], laengeTicks = 0}) {
    if (zerstoert) throw Error('Der Schreibweg ist geschlossen.');
    if (!ziel?.muster) throw Error('Ein Notenziel mit Muster fehlt.');
    if (!weg.length && !setzen.length) return {geaendert: false, bestaetigt: Promise.resolve()};
    const kurz = m => m.id === ziel.muster && m.length.tick < laengeTicks;
    if (laengeTicks && projekt()?.patterns.some(kurz)) {
      const lokal = p => ({...p, automation: schleifenFuellen(p, ziel.muster, laengeTicks), patterns: p.patterns.map(m => (m.id !== ziel.muster ? m
        : {...m, ...(kurz(m) ? {length: {tick: laengeTicks, subTick: 0}} : {}), notes: notenTeilAnwenden(m.notes, {weg, setzen})}))});
      // Eine Absage kommt, bevor etwas in der Schlange steht.
      lokal(projekt());
      return {geaendert: true, bestaetigt: dokument(lokal)};
    }
    const vorher = new Map(noten(ziel.muster).map(n => [n.id, n]));
    let los = stapel.at(-1);
    if (!los || los.art !== 'noten' || !los.offen || los.ziel.muster !== ziel.muster || los.marke !== client.auftraege()) {
      los = neuesLos({art: 'noten', ziel: structuredClone(ziel), weg: new Set(), setzen: new Map(), basis: new Map()});
    }
    // Die Basis einer Kennung ist ihr Stand vor der ersten Berührung in diesem Los. Beim Senden muss der bestätigte
    // Stand ihr gleichen.
    const merke = id => { if (!los.basis.has(id)) los.basis.set(id, text(vorher.get(id))); };
    for (const id of weg) {
      merke(id);
      los.setzen.delete(id);
      if (los.basis.get(id) !== null) los.weg.add(id);
    }
    for (const note of setzen) {
      merke(note.id);
      los.weg.delete(note.id);
      los.setzen.set(note.id, note);
    }
    version++;
    stand = 'sichert'; satz = '';
    melde('eigen');
    return {geaendert: true, bestaetigt: los.auftrag};
  }

  function aendereNotenListe(ziel, liste, basis = noten(ziel.muster)) {
    return aendereNoten({ziel, ...notenVergleich(basis, liste)});
  }

  function tat(rumpf, lokal = null) {
    if (zerstoert) throw Error('Der Schreibweg ist geschlossen.');
    const eigen = structuredClone(rumpf);
    // Ein Preset rechnet seinen Stand aus der Quittung der Engine: kein Neulesen, keine Sperre.
    if (!lokal && eigen?.tat === 'geraetPreset') lokal = presetAusAntwort(eigen);
    const los = neuesLos({art: 'tat', rumpf: eigen, lokal});
    version++; stand = 'sichert'; satz = ''; melde('eigen');
    return los.auftrag;
  }

  /**
   * Eine Änderung am ganzen Dokument in derselben Schlange: sofort in der Sicht, ein Rückgängig-Schritt, nichts
   * gesperrt. `lokal(projekt)` gibt eine neue Fassung und darf mehrmals gerufen werden (nach einem Konflikt).
   */
  function dokument(lokal) {
    if (zerstoert) throw Error('Der Schreibweg ist geschlossen.');
    const los = neuesLos({art: 'tat', rumpf: {tat: 'dokument'}, lokal});
    version++; stand = 'sichert'; satz = ''; melde('eigen');
    return los.auftrag;
  }

  function pruefen(los) {
    const jetzt = new Map(bestaetigtNoten(los.ziel.muster).map(n => [n.id, n]));
    let verworfen = 0;
    for (const [id, basis] of los.basis) {
      if (!los.weg.has(id) && !los.setzen.has(id)) continue;
      if (text(jetzt.get(id)) === basis) continue;
      los.weg.delete(id); los.setzen.delete(id); verworfen++;
    }
    return verworfen;
  }

  /** Taten, die ihr ganzes Ziel nennen: Ihre Vorwegnahme ist genau der Stand, den die Engine schreibt. */
  const OHNE_LESEN = new Set(['musterSchwung', 'ketteSetzen']);
  /**
   * Der Weg einer Tat zur Engine. Reine Werte mit Vorwegnahme gehen ohne Neulesen des ganzen Dokuments und ohne Sperre
   * hinaus.
   */
  function tatSenden(los) {
    if ((nurWerte(los) || OHNE_LESEN.has(los.rumpf?.tat)) && los.lokal && client.werteTatInReihe) return client.werteTatInReihe(los.rumpf, los.lokal);
    if (los.rumpf?.tat === 'fahrtSetzen' && client.fahrtTatInReihe) return client.fahrtTatInReihe(los.rumpf, los.lokal);
    if (los.rumpf?.tat === 'dokument') return client.dokumentInReihe(los.lokal);
    return client.tatInReihe(los.rumpf);
  }

  async function senden(los) {
    if (!stapel.includes(los)) return;
    los.offen = false;
    try {
      // Hat eine andere Sitzung geschrieben, wird vor dem Senden gelesen: für Noten wie für Taten. Scheitert das
      // Lesen, bleibt der fremde Stand bekannt: Der nächste Griff liest dann noch einmal.
      if (fremdBekannt) {
        fremdBekannt = false;
        try { await client.nachLesen(); } catch (e) { fremdBekannt = true; throw e; }
      }
      if (los.art === 'tat') {
        for (let versuch = 0; ; versuch++) {
          try {
            const vorher = client.roh()?.revision ?? null;
            await tatSenden(los);
            geschriebenSeitLeer = true; if (!nurWerte(los) || schaltetBahnen(los)) strukturSeitLeer = true;
            if (nurKlang(los) && klangTatBestaetigt) {
              try { klangTatBestaetigt({vorher, nachher: client.roh()?.revision ?? null, tat: los.rumpf.tat}); }
              catch { /* Ein Zuhörer bricht die Schlange nicht. */ }
            }
            break;
          }
          catch (e) {
            // 409 heißt: nicht angewendet. Einmal den fremden Stand lesen und dieselbe Tat darauf wiederholen —
            // Gerätetaten setzen absolute Werte, und jede Tat gilt danach auf dem neuen Stand genau einmal.
            if (!e?.konflikt || versuch > 0) throw e;
            await client.nachLesen();
          }
        }
      }
      else {
        for (let versuch = 0; ; versuch++) {
          verworfenSeitLeer += pruefen(los);
          if (!los.weg.size && !los.setzen.size) break;
          try {
            await client.notenTeilSenden({ziel: los.ziel, weg: [...los.weg], setzen: [...los.setzen.values()]});
            geschriebenSeitLeer = true;
            strukturSeitLeer = true;
            break;
          } catch (e) {
            // 409: einmal den fremden Stand lesen und die eigenen Kennungen neu anwenden; was er verändert hat, fällt weg.
            if (!e?.konflikt || versuch > 0) throw e;
            await client.nachLesen();
          }
        }
      }
      stapel = stapel.filter(l => l !== los);
      version++;
      if (!stapel.length) leer();
      else melde('bestaetigt');
    } catch (e) {
      stapel = stapel.filter(l => l !== los); version++;
      const losart = losartVon(los);
      fehlerSeitLeer = {stand: e?.konflikt ? 'konflikt' : 'fehler',
        satz: e?.konflikt ? KONFLIKT_SATZ[losart] : `Nicht gesichert: ${e?.message ?? e}`, losart, auftrag: los.rumpf ?? {ziel: los.ziel}};
      if (!stapel.length) leer();
      else { stand = fehlerSeitLeer.stand; satz = fehlerSeitLeer.satz; melde(stand, {gescheitert: true, losart, auftrag: fehlerSeitLeer.auftrag}); }
      // Auch wer auf dieses Los wartet (die Karten im Dock), zeigt Namen statt Kennungen. Ein Fehler des Browsers
      // (Abbruch, Netz) hat keine eigene `message` und bleibt, wie er ist.
      if (lesbar && e instanceof Error && Object.hasOwn(e, 'message')) e.message = lesbar(e.message);
      throw e;
    }
  }

  function leer() {
    const verworfen = verworfenSeitLeer, geschrieben = geschriebenSeitLeer, struktur = strukturSeitLeer, fehler = fehlerSeitLeer;
    verworfenSeitLeer = 0; geschriebenSeitLeer = false; strukturSeitLeer = false; fehlerSeitLeer = null;
    if (fehler) { stand = fehler.stand; satz = fehler.satz; melde(fehler.stand, {gescheitert: true, losart: fehler.losart, auftrag: fehler.auftrag}); }
    else if (verworfen) { stand = 'konflikt'; satz = KONFLIKT_SATZ.noten; melde('konflikt', {losart: 'noten'}); }
    else { stand = 'gesichert'; satz = ''; melde('bestaetigt'); }
    if (geschrieben && struktur && !folgt()) liveNachziehen();
  }

  /** Rückfall ohne `folgen`: nach leerer Schlange einmal aktivieren, höchstens eine Aktivierung unterwegs. */
  function liveNachziehen() {
    if (!aktivieren || zerstoert) return;
    if (aktivUnterwegs) { aktivNochmal = true; return; }
    aktivUnterwegs = true;
    Promise.resolve().then(() => aktivieren()).catch(() => {}).finally(() => {
      aktivUnterwegs = false;
      if (aktivNochmal && !stapel.length && !zerstoert) { aktivNochmal = false; liveNachziehen(); }
    });
  }

  return {
    noten, projekt, aendereNoten, aendereNotenListe, tat, dokument,
    neueKennung: () => kennung(),
    ausstehend: () => stapel.reduce((n, l) => n + (l.art === 'tat' ? 1 : l.weg.size + l.setzen.size), 0),
    zustand: () => stand,
    satz: () => satz,
    /** Die Notenlose, die noch keine Quittung haben, als Daten für das Tagebuch. */
    offeneNoten: () => stapel.filter(l => l.art === 'noten' && l.weg.size + l.setzen.size > 0)
      .map(l => ({ziel: l.ziel, weg: [...l.weg], setzen: [...l.setzen.values()], basis: [...l.basis]})),
    /**
     * Reglerzüge ohne Quittung und ein noch nicht gesichertes Tempo, samt der Revision, auf der sie stehen. Taten nennen ihren Ort
     * selbst; das Tempo gehört dem Sequenzer, der gerade offen ist (`adresse`).
     */
    offeneWerte(tempo = null) {
      const taten = stapel.filter(l => l.art === 'tat' && TAGEBUCH_TATEN.has(l.rumpf?.tat)).map(l => l.rumpf), {revision, adresse} = client.roh() ?? {};
      return revision && (taten.length || tempo !== null) ? [{art: 'werte', revision, adresse, tempo: tempo?.bpm ?? null, tempoMuster: tempo?.muster ?? null, taten}] : [];
    },
    /**
     * Trägt solche Lose eines beendeten Fensters nach. Jede Kennung muss noch auf ihrer Basis stehen: Was schon geschrieben
     * ist oder jemand anders verändert hat, fällt weg. Werte setzen absolut und haben keine Basis je Kennung.
     */
    nachtragen(lose, {tempoSetzen = null} = {}) {
      let anzahl = 0;
      const {revision, adresse} = client.roh() ?? {};
      for (const los of lose) {
        if (los?.art === 'werte') {
          if (!revision || los.revision !== revision) continue;
          for (const rumpf of los.taten ?? []) { tat(rumpf); anzahl++; }
          if (tempoSetzen && Number.isFinite(los.tempo) && los.adresse === adresse) { tempoSetzen({bpm: los.tempo, muster: los.tempoMuster ?? null}); anzahl++; }
          continue;
        }
        if (!projekt()?.patterns?.some(m => m.id === los?.ziel?.muster)) continue;
        const jetzt = new Map(noten(los.ziel.muster).map(n => [n.id, n])), basis = new Map(los.basis);
        const passt = id => basis.has(id) && text(jetzt.get(id)) === basis.get(id);
        const weg = los.weg.filter(passt), setzen = los.setzen.filter(n => passt(n.id));
        if (weg.length + setzen.length === 0) continue;
        aendereNoten({ziel: los.ziel, weg, setzen}); anzahl += weg.length + setzen.length;
      }
      return anzahl;
    },
    abonniere(fn) { abos.add(fn); return () => abos.delete(fn); },
    /** Eine andere Sitzung hat geschrieben: Vor dem nächsten Senden wird einmal gelesen (spart die Absage 409). */
    fremdGeschrieben({revision} = {}) {
      if (revision && revision === client.roh()?.revision) return;
      fremdBekannt = true;
      melde('fremd');
    },
    neuGelesen() { if (zerstoert) return; fremdBekannt = false; version++; melde('gelesen'); },
    /** Wartet, bis alles bisher Eingereihte quittiert oder gescheitert ist. */
    fertig: () => Promise.allSettled(stapel.map(l => l.auftrag)).then(() => undefined),
    zerstoere() { zerstoert = true; abos.clear(); stapel = []; version++; },
  };
}
