// Das ganze Stück auf einen Blick, ohne DOM: welche Zeilen es hat, was in welchem Takt klingt und was eine Pause wegnimmt.
// Wie aus einem Muster ein ganzes Stück wird, steht in `stueck-bau.js`.
import { STIMMFARBEN, geraeteListe, geraetFarbeVon } from './seq-geraete-rack.js';
import { klangGruppe, spurNamen } from './seq-mixer-modell.js';
import { seqBesitzer } from './seq-projekt.js';

export const TAKT = 3840;
export const MAL_MAX = 64, GLIEDER_MAX = 64;

const tickVon = (z) => (z?.tick ?? 0) + (z?.subTick ?? 0) / 4294967296;
const zeit = (tick) => ({ tick: Math.round(tick), subTick: 0 });
const tonVon = (p) => (typeof p === 'number' ? p : Number(p?.note ?? p?.midi ?? p?.key ?? 60));

// ── Zeilen ─────────────────────────────────────────────────────────────────

/** Trommeln stehen nach ihrer Aufgabe zusammen, gleich aus welchem Gerät: So lässt sich „erst die Hats, dann der Clap“ malen. */
const SCHLAG = Object.freeze([
  { rolle: 'kick', name: 'Kick', symbol: 'kick', wort: /^(kick|rumble|grollen|bassdrum)/i },
  { rolle: 'clap', name: 'Clap', symbol: 'clap', wort: /^(clap|snare|rim)/i },
  { rolle: 'hats', name: 'Hats', symbol: 'hatzu', wort: /^(hat|hi-?hat|ride|crash|cymbal|becken)/i },
  { rolle: 'schlagwerk', name: 'Schlagwerk', symbol: 'geraetasphodelos', wort: /./ },
]);
const TROMMELN = new Set(['clubdrums', 'analogdrums', 'lightdrums', 'percussion']);
const STIMMEN = new Set(['choir', 'tutti', 'slicer']);
export const ROLLEN = Object.freeze(['kick', 'clap', 'hats', 'schlagwerk', 'bass', 'melodie', 'chor', 'flaeche', 'uebergang']);
/** Darunter ist ein Ton Bass, darüber Melodie (mittlere Tonhöhe der Spur). Ein Klang, der im Mittel einen halben Takt steht, ist Fläche. */
const BASS_BIS = 48, FLAECHE_AB = TAKT / 2;

/** Noten je Spur eines Musters: Anzahl, Summe der Höhen und Längen, tiefster und höchster Ton. Einmal je Musterstand gerechnet. */
const MASS = new WeakMap();
function massVon(muster) {
  let je = MASS.get(muster);
  if (je) return je;
  MASS.set(muster, je = new Map());
  for (const n of muster.notes ?? []) {
    let s = je.get(n.trackId);
    if (!s) je.set(n.trackId, s = { zahl: 0, hoehe: 0, laenge: 0, tief: 127, hoch: 0 });
    const t = tonVon(n.pitch);
    s.zahl++; s.hoehe += t; s.laenge += tickVon(n.duration); s.tief = Math.min(s.tief, t); s.hoch = Math.max(s.hoch, t);
  }
  return je;
}
const dazu = (a, b) => ({ zahl: a.zahl + b.zahl, hoehe: a.hoehe + b.hoehe, laenge: a.laenge + b.laenge, tief: Math.min(a.tief, b.tief), hoch: Math.max(a.hoch, b.hoch) });
/** Dasselbe über alle Muster. */
function spurMass(projekt) {
  const alle = new Map();
  for (const m of projekt.patterns ?? []) for (const [id, s] of massVon(m)) { const a = alle.get(id); alle.set(id, a ? dazu(a, s) : s); }
  return alle;
}

function klangRolle(art, zahl, hoehe, laenge) {
  if (art === 'transitionfx') return 'uebergang';
  if (STIMMEN.has(art)) return 'chor';
  if (art === 'strings' || art === 'guitar') return laenge / zahl >= FLAECHE_AB ? 'flaeche' : 'melodie';
  if (hoehe / zahl < BASS_BIS) return 'bass';
  return laenge / zahl >= FLAECHE_AB ? 'flaeche' : 'melodie';
}

/**
 * Die Zeilen des Stücks: zuerst die Trommeln nach Aufgabe, dann je Gerät eine, dann einzelne Spuren. Was nirgends eine Note
 * hat, fehlt. `ids` sind die Spuren der Zeile, `nr` die erste davon mit Noten (für die Auswahl).
 * @returns {{ id: string, name: string, symbol: string|null, farbe: string, rolle: string, ids: string[], nr: number, trommel: boolean }[]}
 */
export function ablaufZeilen(projekt, adresse = 'global', { katalog = null, symbolVon = () => null, spurSymbolVon = () => null } = {}) {
  const spuren = seqBesitzer(projekt, adresse).spuren, mass = spurMass(projekt), nr = new Map(spuren.map((s, i) => [s.id, i]));
  const schlag = new Map(), zeilen = [], vergeben = new Set(), namen = spurNamen(projekt, adresse);
  const trommel = (id, wort, farbe) => {
    const g = SCHLAG.find((s) => s.wort.test(wort));
    if (!schlag.has(g.rolle)) schlag.set(g.rolle, { id: g.rolle, name: g.name, symbol: g.symbol, farbe, rolle: g.rolle, ids: [], trommel: true });
    schlag.get(g.rolle).ids.push(id);
  };
  for (const g of adresse === 'global' ? geraeteListe(projekt) : []) {
    const ids = (g.rollen ?? []).map((r) => r?.spur).filter((id) => nr.has(id));
    for (const id of ids) vergeben.add(id);
    const farbe = geraetFarbeVon(g.art, katalog);
    if (TROMMELN.has(g.art)) { for (const r of g.rollen ?? []) if (mass.has(r?.spur) && nr.has(r.spur)) trommel(r.spur, r.rolle, farbe); continue; }
    const teile = ids.map((id) => mass.get(id)).filter(Boolean);
    if (!teile.length) continue;
    const s = teile.reduce(dazu);
    zeilen.push({ id: g.id, name: g.name || 'Gerät', symbol: symbolVon(g), farbe, rolle: klangRolle(g.art, s.zahl, s.hoehe, s.laenge), ids, trommel: false });
  }
  spuren.forEach((spur, i) => {
    const m = mass.get(spur.id); if (!m || vergeben.has(spur.id)) return;
    // Der Name des Racks: „global 1“ sagt niemandem, dass hier die Kick steht, auch der Rolle nicht.
    const name = namen.get(spur.id) || spur.name || `Spur ${i + 1}`, farbe = STIMMFARBEN[i % 8];
    if (m.tief === m.hoch && SCHLAG.slice(0, 3).some((s) => s.wort.test(name))) trommel(spur.id, name, farbe);
    else {
      // Ein Ton allein heißt noch nicht Trommel: Ein Bass bleibt auch auf dem Grundton ein Bass.
      const schlaegt = m.tief === m.hoch && !['bass', 'synth'].includes(klangGruppe(spur)) && !/bass/i.test(name);
      zeilen.push({ id: spur.id, name, symbol: spurSymbolVon(spur), farbe, rolle: schlaegt ? 'schlagwerk' : klangRolle('', m.zahl, m.hoehe, m.laenge), ids: [spur.id], trommel: schlaegt });
    }
  });
  const alle = [...schlag.values(), ...zeilen];
  for (const z of alle) z.nr = Math.min(...z.ids.filter((id) => mass.has(id)).map((id) => nr.get(id)));
  return alle.sort((a, b) => ROLLEN.indexOf(a.rolle) - ROLLEN.indexOf(b.rolle) || a.nr - b.nr);
}

/**
 * Von allen Zeilen die, die in diesen Gliedern Noten haben: Eine Bahn ohne Inhalt nähme den klingenden nur die Höhe. Steht
 * nirgends etwas, bleiben alle stehen.
 */
export function zeilenImStueck(projekt, glieder, zeilen) {
  const da = new Set(glieder.map((g) => g.muster)), spuren = new Set((projekt?.patterns ?? []).filter((m) => da.has(m.id)).flatMap((m) => [...massVon(m).keys()]));
  const aus = zeilen.filter((z) => z.ids.some((id) => spuren.has(id)));
  return aus.length ? aus : zeilen;
}

// ── Glieder und Pausen ─────────────────────────────────────────────────────

/**
 * Die Kette, wie die Ansicht sie braucht: Platz, Muster, Takte je Durchgang, Wiederholungen, Name, Pausen je Spur, Fahrten im
 * Stück. `rest` ist, was ein Glied sonst noch trägt: Es reist mit, auch wenn diese Ansicht es nicht kennt.
 */
export function ablaufGlieder(projekt, adresse = 'global') {
  const { zustand, muster } = seqBesitzer(projekt, adresse);
  return (zustand.chain ?? []).flatMap(({ patternId, repeats, name, pauses, sweeps, ...rest }) => {
    const platz = muster.findIndex((m) => m.id === patternId), m = muster[platz];
    return m ? [{ platz, muster: m.id, takte: tickVon(m.length) / TAKT, mal: Math.max(1, repeats ?? 1), name: name ?? '', pausen: pausenLesen(pauses), fahrten: sweeps ?? [], rest }] : [];
  });
}

/** Ein Muster als einziges Glied: So zeigt der Ablauf auch ein Stück, das noch keine Kette hat. */
export function gliedAusMuster(projekt, adresse, platz, mal = 1) {
  const m = seqBesitzer(projekt, adresse).muster[platz];
  return m ? { platz, muster: m.id, takte: tickVon(m.length) / TAKT, mal, name: '', pausen: new Map(), fahrten: [], rest: {} } : null;
}

/** Spur → geordnete, verschmolzene Bereiche `[von, bis)` in Ticks. */
export function pausenLesen(pausen) {
  const je = new Map();
  for (const p of pausen ?? []) {
    const von = tickVon(p?.from), bis = tickVon(p?.to);
    if (!(bis > von)) continue;
    for (const id of p.trackIds ?? []) je.set(id, bereicheMit(je.get(id), von, bis));
  }
  return je;
}

function bereicheMit(liste, von, bis) {
  const neu = [];
  for (const [a, b] of liste ?? []) {
    if (b < von || a > bis) neu.push([a, b]); else { von = Math.min(von, a); bis = Math.max(bis, b); }
  }
  neu.push([von, bis]);
  return neu.sort((x, y) => x[0] - y[0]);
}

const bereicheOhne = (liste, von, bis) => (liste ?? []).flatMap(([a, b]) => (b <= von || a >= bis ? [[a, b]]
  : [...(a < von ? [[a, von]] : []), ...(b > bis ? [[bis, b]] : [])]));

/** Setzt (`an`) oder nimmt eine Pause der Spuren `ids` im Bereich `[von, bis)`; gibt neue Pausen zurück. */
export function pauseSetzen(pausen, ids, von, bis, an) {
  const neu = new Map(pausen);
  for (const id of ids) {
    const l = an ? bereicheMit(neu.get(id), von, bis) : bereicheOhne(neu.get(id), von, bis);
    if (l.length) neu.set(id, l); else neu.delete(id);
  }
  return neu;
}

export const pausiert = (pausen, id, tick) => !!pausen.get(id)?.some(([a, b]) => tick >= a && tick < b);

/** Die Pausen in der Form der Datei: Spuren mit demselben Bereich stehen zusammen, immer in derselben Ordnung. */
export function pausenSchreiben(pausen, ende = Infinity) {
  const je = new Map();
  for (const [id, liste] of pausen) for (const [von, bis] of liste) {
    if (von >= ende) continue;
    const marke = `${Math.round(von)}-${Math.round(bis)}`;
    if (!je.has(marke)) je.set(marke, { trackIds: [], from: zeit(von), to: zeit(bis) });
    je.get(marke).trackIds.push(id);
  }
  return [...je.values()].map((p) => ({ ...p, trackIds: p.trackIds.sort() }))
    .sort((a, b) => a.from.tick - b.from.tick || a.to.tick - b.to.tick || (a.trackIds[0] < b.trackIds[0] ? -1 : 1));
}

/** Die Glieder in der Form der Datei. */
export const gliederSchreiben = (glieder) => glieder.map((g) => {
  const ende = g.takte * g.mal * TAKT, pauses = pausenSchreiben(g.pausen ?? new Map(), ende), sweeps = (g.fahrten ?? []).filter((f) => f.points?.length), name = (g.name ?? '').trim().slice(0, 120);
  return { patternId: g.muster, repeats: g.mal, ...(name ? { name } : {}), ...(pauses.length ? { pauses } : {}), ...(sweeps.length ? { sweeps } : {}), ...g.rest };
});

/** Die Tat und ihre Vorwegnahme für den Schreibweg. */
export function ketteTat(adresse, glieder, an) {
  const kette = gliederSchreiben(glieder), gilt = an && kette.length > 0;
  const setze = (zustand) => ({ ...zustand, chain: kette, chainEnabled: gilt });
  return [{ tat: 'ketteSetzen', seqDeck: adresse === 'global' ? null : adresse, glieder: kette, an: gilt }, (p) => (adresse === 'global'
    ? { ...p, globalSequencer: { ...p.globalSequencer, state: setze(p.globalSequencer.state) } }
    : { ...p, decks: p.decks.map((d) => (d.address === adresse.charCodeAt(0) - 97 ? { ...d, sequencer: setze(d.sequencer) } : d)) })];
}

export const stueckTakte = (glieder) => glieder.reduce((s, g) => s + g.takte * g.mal, 0);

/** „6:07“ aus Takten und Tempo. */
export function dauerText(takte, bpm) {
  const s = Math.round(takte * 240 / (bpm > 0 ? bpm : 120));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/** Ein Glied an eine andere Stelle: `nach` zählt die Lücken vor dem Umlegen (0 = ganz vorn). */
export function gliedVersetzen(glieder, von, nach) {
  const neu = glieder.slice(), [g] = neu.splice(von, 1);
  neu.splice(nach > von ? nach - 1 : nach, 0, g);
  return neu;
}

// ── Was klingt wann ────────────────────────────────────────────────────────

export const REST_AB = TAKT;

/**
 * Eine Note `[von, bis)` nach den Pausen ihrer Spur: Stücke `{ von, bis, klingt }`. Was klingt, ist hell; der Rest bleibt als
 * Schatten sichtbar, damit man sieht, was man zurückholen kann.
 */
export function notenStuecke(von, bis, bereiche) {
  if (!bereiche?.length) return [{ von, bis, klingt: true }];
  const aus = [];
  let ab = von;
  for (const [a, b] of bereiche) {
    if (b <= ab) continue;
    if (a >= bis) break;
    if (a > ab) aus.push({ von: ab, bis: a, klingt: ab === von || bis - ab >= REST_AB });
    aus.push({ von: Math.max(ab, a), bis: Math.min(b, bis), klingt: false });
    ab = b;
    if (ab >= bis) return aus;
  }
  aus.push({ von: ab, bis, klingt: ab === von || bis - ab >= REST_AB });
  return aus;
}

/**
 * Je Muster und Zeile die Noten als Zahlen `[Beginn, Ende, Lage, Spur]`, dazu tiefste und höchste Lage. Die Lage ist die
 * Tonhöhe, in einer Trommelzeile der Platz der Spur. `merk` behält je Muster das Ergebnis, solange Muster und Zeilen dieselben
 * sind: Ein Griff an einer Note rechnet nur ihr Muster neu.
 */
export function musterNoten(projekt, adresse, zeilen, merk = new Map()) {
  const je = new Map(), zeileVon = new Map();
  zeilen.forEach((z, i) => z.ids.forEach((id, k) => zeileVon.set(id, [i, k])));
  for (const m of seqBesitzer(projekt, adresse).muster) {
    const alt = merk.get(m.id);
    if (alt?.muster === m && alt.zeilen === zeilen) { je.set(m.id, alt.satz); continue; }
    const satz = zeilen.map(() => ({ noten: [], tief: 127, hoch: 0 })), ende = tickVon(m.length);
    for (const n of m.notes ?? []) {
      const ort = zeileVon.get(n.trackId); if (!ort) continue;
      const von = tickVon(n.start); if (von >= ende) continue;
      const s = satz[ort[0]], t = zeilen[ort[0]].trommel ? ort[1] : tonVon(n.pitch);
      s.noten.push([von, Math.min(ende, von + Math.max(1, tickVon(n.duration))), t, n.trackId]);
      s.tief = Math.min(s.tief, t); s.hoch = Math.max(s.hoch, t);
    }
    for (const z of satz) z.noten.sort((x, y) => x[0] - y[0]);
    merk.set(m.id, { muster: m, zeilen, satz });
    je.set(m.id, satz);
  }
  return je;
}

/** Welche Takte eines Glieds in einer Zeile klingen (1), nur pausiert sind (2) oder leer bleiben (0). Ohne Pausen wiederholt sich ein
 * Durchgang ganzer Takte, darum wird er dann nur einmal gerechnet. */
export function takteDerZeile(glied, noten) {
  const n = Math.ceil(glied.takte * glied.mal), aus = new Uint8Array(n), lang = glied.takte * TAKT;
  if (glied.mal > 1 && !glied.pausen.size && Number.isInteger(glied.takte)) {
    const einer = takteDerZeile({ ...glied, mal: 1 }, noten);
    for (let d = 0; d < glied.mal; d++) aus.set(einer, d * glied.takte);
    return aus;
  }
  for (let d = 0; d < glied.mal; d++) for (const [von, bis, , id] of noten) {
    for (const s of notenStuecke(von + d * lang, bis + d * lang, glied.pausen.get(id))) {
      const a = Math.floor(s.von / TAKT), b = Math.min(n - 1, Math.floor((s.bis - 1) / TAKT));
      for (let k = a; k <= b; k++) if (s.klingt) aus[k] = 1; else if (!aus[k]) aus[k] = 2;
    }
  }
  return aus;
}

/** Zusammenhängende Takte, in denen eine Zeile spielt; eine Lücke von einem Takt gehört noch dazu. */
export function laeufe(takte, wert = 1) {
  const aus = [];
  for (let i = 0; i < takte.length; i++) {
    if (takte[i] !== wert) continue;
    const l = aus.at(-1);
    if (l && i - l[1] <= 1) l[1] = i + 1; else aus.push([i, i + 1]);
  }
  return aus;
}

/** Geräte, die zugleich spielen, je Takt des ganzen Stücks. */
export function zugleich(glieder, noten) {
  const aus = [];
  for (const g of glieder) {
    const n = Math.ceil(g.takte * g.mal), summe = new Uint8Array(n);
    for (const z of noten.get(g.muster) ?? []) { const t = takteDerZeile(g, z.noten); for (let k = 0; k < n; k++) if (t[k] === 1) summe[k]++; }
    aus.push(...summe);
  }
  return aus;
}

export { tickVon };
