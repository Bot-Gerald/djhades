/**
 * Gesten, Tastatur und Kontextmenü der Piano Roll auf dem Rollenkern.
 *
 * Der reine Teil rechnet Änderungen als Teiländerung `{weg: [id], setzen: [Note]}` an Noten in Projektform
 * (`start`/`duration` als `{tick, subTick}`) und läuft in Node: Setzen, Verschieben, Länge, Anschlag,
 * Quantisieren, Zahlenfelder (auch für eine Auswahl aus vielen Noten, absolut oder relativ „+3“), Kopieren und
 * Einfügen.
 */
import { tasten } from './tasten-system.js';
import { ziehe } from './ziehen.js';
import { notenName } from './piano-roll.js';
import { tickVon, rasten, sichtbareNoten, TASTE_PX } from './rolle-kern.js';
import { mitSilbe } from './noten-silbe.js';
import { aufTonart, inTonart, stufeSchieben, stufeVon } from './tonart.js';

const SUB = 4294967296n;
const klemme = (n, a, b) => Math.max(a, Math.min(b, n));
/** Ton eines neuen Trommelschlags. */
export const TROMMEL_TON = 36;
/**
 * Die Werkzeugtasten der Rolle: eine Tastaturreihe in der Reihenfolge der Knöpfe. Der Schnitt nimmt 1 bis 3; im Studio
 * wählen die Ziffern die Musterplätze, darum hier W, E, R.
 */
export const WERKZEUG_TASTEN = Object.freeze({w: 'zeichnen', e: 'auswaehlen', r: 'loeschen'});

// ── Zeit ───────────────────────────────────────────────────────────────

/** Ein Tick mit Bruchteil als Projektzeit. */
export function zeitAus(tick) {
  const t = Math.floor(tick);
  const sub = Math.round((tick - t) * 4294967296);
  return sub >= 4294967296 ? {tick: t + 1, subTick: 0} : {tick: t, subTick: sub};
}
/** Projektzeit plus ganze Ticks, ohne den Bruchteil anzufassen. */
function plus(zeit, d) { return {tick: (zeit?.tick ?? 0) + d, subTick: zeit?.subTick ?? 0}; }
function einheiten(zeit) { return BigInt(zeit?.tick ?? 0) * SUB + BigInt(zeit?.subTick ?? 0); }
function ausEinheiten(v) { const t = v >= 0n ? v / SUB : (v - SUB + 1n) / SUB; return {tick: Number(t), subTick: Number(v - t * SUB)}; }

/** Der Ursprungseinsatz wandert mit dem Start, wie `notenAusRolle`; vor 0 liegt er bei 0. */
function ursprung(n, d) {
  if (!n.originalStart || !d) return n.originalStart ?? null;
  const t = plus(n.originalStart, d);
  return t.tick < 0 ? {tick: 0, subTick: 0} : t;
}

// ── Änderungen ─────────────────────────────────────────────────────────

/** Wendet eine Teiländerung auf eine Notenliste an: `weg` entfernt, `setzen` ersetzt nach Kennung oder hängt an. */
export function wendeAn(noten, {weg = [], setzen = []} = {}) {
  const raus = new Set(weg), neu = new Map(setzen.map(n => [n.id, n]));
  const liste = [];
  for (const n of noten) {
    if (raus.has(n.id)) continue;
    if (neu.has(n.id)) { liste.push(neu.get(n.id)); neu.delete(n.id); } else liste.push(n);
  }
  for (const n of neu.values()) liste.push(n);
  return liste;
}

/** Eine neue Note an `tick` (ganze Ticks), Länge `dauer` Ticks. */
export function neueNote({id, trackId, tick, pitch, dauer, velocity = 100, mode = 'gate'}) {
  return {id, trackId, start: zeitAus(tick), duration: zeitAus(dauer), pitch: klemme(Math.round(pitch), 0, 127),
    velocity: klemme(Math.round(velocity), 1, 127), releaseVelocity: 0, mode, ratchet: 1, originalStart: null};
}

/**
 * Verschiebt eine Gruppe um ganze Ticks und Halbtöne. Die Gruppe bleibt beisammen: Stößt eine Note an den Anfang,
 * das Musterende oder den Tonumfang, hält die ganze Gruppe dort (wie die DOM-Rolle). Mit `raster` (Ticks) zählen am
 * Musterende nur ganze Schritte: Ein Schlag, der kürzer als sein Schritt ist, ließe sonst einen Rest frei, und die ganze
 * Gruppe rückte um diesen Rest neben das Raster.
 */
export function verschiebe(noten, dTicks, dPitch, laengeTicks, raster = 0) {
  if (!noten.length) return [];
  let lo = -Infinity, hi = Infinity, pLo = -Infinity, pHi = Infinity;
  for (const n of noten) {
    const s = tickVon(n.start), e = s + tickVon(n.duration);
    lo = Math.max(lo, -s); hi = Math.min(hi, Math.max(0, laengeTicks - e));
    pLo = Math.max(pLo, -n.pitch); pHi = Math.min(pHi, 127 - n.pitch);
  }
  let d = klemme(Math.round(dTicks), Math.ceil(lo - 1e-9), Math.max(Math.ceil(lo - 1e-9), Math.floor(hi + 1e-9)));
  if (raster > 0 && d > 0 && d < Math.round(dTicks)) d = Math.round(Math.floor(d / raster + 1e-9) * raster);
  const dp = klemme(Math.round(dPitch), pLo, pHi);
  if (!d && !dp) return [];
  return noten.map(n => ({...n, start: d ? plus(n.start, d) : n.start, pitch: n.pitch + dp,
    ...(n.originalStart ? {originalStart: ursprung(n, d)} : {})}));
}

/**
 * Verschieben mit Tonartschloss: Der gegriffene Ton (`anker`) landet auf einem Ton der Tonart, die Gruppe geht dieselbe
 * Zahl Leiterstufen mit, so bleibt ein Akkord in der Tonart. Leiterfremde Noten behalten ihren Abstand zur Stufe; ohne
 * senkrechten Weg ändert sich kein Ton. Stößt die Gruppe an den Tonumfang, gilt die Halbtonverschiebung.
 */
export function verschiebeTonart(noten, dTicks, dPitch, laengeTicks, tonart, anker, raster = 0) {
  if (!dPitch || !tonart) return verschiebe(noten, dTicks, dPitch, laengeTicks, raster);
  const ziel = aufTonart(tonart, klemme(anker + Math.round(dPitch), 0, 127));
  const stufen = stufeVon(tonart, ziel).stufe - stufeVon(tonart, anker).stufe;
  const toene = noten.map(n => (inTonart(tonart, anker) || n.pitch !== anker ? stufeSchieben(tonart, n.pitch, stufen) : ziel));
  if (toene.some(t => t < 0 || t > 127)) return verschiebe(noten, dTicks, dPitch, laengeTicks, raster);
  const zeit = verschiebe(noten, dTicks, 0, laengeTicks, raster);
  if (!zeit.length && toene.every((t, k) => t === noten[k].pitch)) return [];
  return (zeit.length ? zeit : noten).map((n, k) => ({...n, pitch: toene[k]}));
}

/**
 * Trommelansicht: verschiebt eine Gruppe um ganze Ticks und um Zeilen (Instrumente). Eine Zeile tiefer heißt die
 * nächste Spur im Rack; die Tonhöhe bleibt. Die Gruppe hält wie `verschiebe` beisammen, oben und unten an der letzten
 * Zeile.
 */
export function verschiebeZeilen(noten, dTicks, dZeilen, laengeTicks, {zeileVon, spurVon, zahl}, raster = 0) {
  if (!noten.length) return [];
  const zeit = verschiebe(noten.map(n => ({...n, pitch: 0})), dTicks, 0, laengeTicks, raster);
  let lo = -Infinity, hi = Infinity;
  for (const n of noten) { const v = zeileVon(n.trackId); lo = Math.max(lo, -v); hi = Math.min(hi, zahl - 1 - v); }
  const dz = klemme(Math.round(dZeilen), lo, hi);
  if (!zeit.length && !dz) return [];
  return noten.map((n, k) => {
    const neu = {...n};
    if (zeit.length) { neu.start = zeit[k].start; if (n.originalStart) neu.originalStart = zeit[k].originalStart; }
    if (dz) neu.trackId = spurVon(zeileVon(n.trackId) + dz);
    return neu;
  });
}

/**
 * Strg beim Ziehen: Aus verschobenen Noten (`neu`, in der Reihenfolge von `noten`) werden Kopien mit eigener Kennung.
 * Was auf seiner Stelle bliebe, entfällt: Zwei gleiche Noten übereinander klängen doppelt und sähen aus wie eine.
 */
export function alsKopie(noten, neu, ids) {
  const stelle = n => `${n.trackId} ${n.pitch} ${tickVon(n.start)}`;
  return neu.map((n, k) => ({...n, id: ids[k]})).filter((n, k) => stelle(n) !== stelle(noten[k]));
}

/**
 * Akzent (X) und Gleiten (B) für eine Auswahl, gerechnet nur mit den Notenregeln der Geräte, die als `regeln`
 * hereinkommen. `noten` sind alle Noten des Musters (Gleiten braucht die Folgenote), `ids` die gewählten Noten auf
 * Gerätespuren. Gibt `{aenderung, text}`; `aenderung` ist leer, wenn nichts zu tun ist, `text` sagt dann warum.
 */
export function geraetAenderung(regeln, art, noten, ids) {
  if (!ids.length) return {aenderung: null, text: 'Keine Note einer Gerätespur gewählt'};
  const a = art === 'akzent' ? regeln.akzentFuerAuswahl(noten, ids) : regeln.gleitenFuerAuswahl(noten, ids);
  if (!a.weg?.length && !a.setzen?.length) {
    return {aenderung: null, text: a.gesperrt ?? (art === 'akzent' ? 'Akzent unverändert' : 'Gleiten unverändert')};
  }
  let text;
  if (art === 'akzent') text = a.setzen.every(n => n.velocity >= 120) ? 'Akzent gesetzt' : 'Akzent gelöst';
  else {
    const alt = new Map(noten.map(n => [n.id, tickVon(n.duration)]));
    text = a.setzen.some(n => tickVon(n.duration) > (alt.get(n.id) ?? 0)) ? 'Gleiten gesetzt' : 'Gleiten gelöst';
  }
  return {aenderung: {weg: a.weg ?? [], setzen: a.setzen ?? []}, text: a.gesperrt ? `${text} · ${a.gesperrt}` : text};
}

/** Ändert die Länge jeder Note um ganze Ticks, mindestens `minDauer`, nie über das Musterende. */
export function laengeZiehen(noten, dTicks, minDauer, laengeTicks) {
  const d = Math.round(dTicks);
  const raus = [];
  for (const n of noten) {
    const s = tickVon(n.start), alt = tickVon(n.duration);
    const ziel = klemme(alt + d, Math.min(minDauer, alt), Math.max(Math.min(minDauer, alt), laengeTicks - s));
    if (Math.abs(ziel - alt) < 1e-9) continue;
    raus.push({...n, duration: ziel === alt + d ? plus(n.duration, d) : zeitAus(ziel)});
  }
  return raus;
}

/** Anschlag relativ (`d`), absolut (`wert`) oder je Note (`werte`: Kennung → Anschlag), 1 bis 127. */
export function anschlag(noten, {d = 0, wert = null, werte = null} = {}) {
  const raus = [];
  for (const n of noten) {
    const v = klemme(Math.round(werte?.get(n.id) ?? wert ?? n.velocity + d), 1, 127);
    if (v !== n.velocity) raus.push({...n, velocity: v});
  }
  return raus;
}

/**
 * Ein Strich durch die Anschlagbahn von der Stelle `von` zur Stelle `bis` (je `{tick, wert}`): Jede Note, deren Säule
 * dazwischen steht, bekommt den Anschlag auf der Geraden, auch wenn der Zeiger über sie hinwegspringt. Steht er auf der
 * Säule, gilt seine Höhe. `breit` ist die Säulenbreite in Ticks.
 */
export function streicheAnschlag(noten, von, bis, breit = 0, werte = new Map()) {
  const [a, b] = von.tick <= bis.tick ? [von, bis] : [bis, von];
  for (const n of noten) {
    const links = tickVon(n.start), rechts = links + breit;
    if (links > b.tick || rechts < a.tick) continue;
    const t = klemme(links + breit / 2, a.tick, b.tick);
    const wert = bis.tick >= links && bis.tick <= rechts ? bis.wert
      : a.wert + (b.wert - a.wert) * (t - a.tick) / (b.tick - a.tick);
    werte.set(n.id, klemme(Math.round(wert), 1, 127));
  }
  return werte;
}

/**
 * Welche Noten ein Strich ändert, der bei `tick` ansetzt: mindestens zwei gewählte, wenn der Ansatz in ihrem Zeitraum
 * liegt (`rand` Ticks Luft), sonst alle. So bleibt eine Auswahl drei Takte weiter kein stummer Riegel.
 */
export function strichNoten(noten, wahl, tick, rand = 0) {
  if (wahl.length < 2) return noten;
  const zeiten = wahl.map(n => tickVon(n.start));
  return tick >= Math.min(...zeiten) - rand && tick <= Math.max(...zeiten) + rand ? wahl : noten;
}

/** Rastet den Beginn jeder Note auf das nächste Raster (`raster` Ticks); Länge und Ursprung bleiben. */
export function quantisiere(noten, raster, laengeTicks) {
  if (!(raster > 0)) return [];
  const raus = [];
  for (const n of noten) {
    const s = tickVon(n.start);
    let ziel = rasten(s, raster, 'nah');
    if (ziel >= laengeTicks) ziel -= raster;
    ziel = Math.max(0, ziel);
    if (Math.abs(ziel - s) > 1e-9) raus.push({...n, start: {tick: ziel, subTick: 0}});
  }
  return raus;
}

// ── Zahlenfelder ───────────────────────────────────────────────────────

/** Die Felder der Fußzeile: Ton (MIDI), Länge (Sechzehntel), Anschlag, und bei Kokytos die Silbe (0: keine eigene). */
export const FELDER = Object.freeze([
  {name: 'pitch', text: 'Ton', min: 0, max: 127},
  {name: 'dauer', text: 'Länge', min: 0, max: 4096},
  {name: 'velocity', text: 'Anschlag', min: 1, max: 127},
  {name: 'silbe', text: 'Silbe', min: 0, max: 64},
]);

function feldVon(n, feld, ppq) {
  if (feld === 'dauer') return tickVon(n.duration) / (ppq / 4);
  return n[feld] ?? 0;
}

/** Der Wert eines Felds über die Auswahl: eine Zahl, oder `gemischt`, wenn die Noten verschieden sind. */
export function feldWert(noten, feld, ppq = 960) {
  if (!noten.length) return {wert: null, gemischt: false};
  const erster = feldVon(noten[0], feld, ppq);
  for (const n of noten) if (Math.abs(feldVon(n, feld, ppq) - erster) > 1e-9) return {wert: null, gemischt: true};
  return {wert: +erster.toFixed(4), gemischt: false};
}

/** Liest eine Eingabe: „5“ absolut, „+3“ und „-2“ (auch mit U+2212) relativ, Komma oder Punkt. Sonst `null`. */
export function leseEingabe(text) {
  const t = String(text ?? '').trim().replace(/−/g, '-').replace(',', '.');
  const m = /^([+-])?\s*(\d+(?:\.\d+)?|\.\d+)$/.exec(t);
  if (!m) return null;
  const zahl = Number(m[2]);
  return m[1] ? {relativ: true, zahl: m[1] === '-' ? -zahl : zahl} : {relativ: false, zahl};
}

/** Setzt ein Feld für jede Note der Auswahl. Relativ wirkt auf jede Note um denselben Betrag; `singt(n)` nennt die Silbe, von der es bei einer
 * Note ohne eigene ausgeht. */
export function feldSetzen(noten, feld, eingabe, {ppq = 960, laengeTicks, singt = n => n.silbe ?? 0}) {
  if (!eingabe || !noten.length) return [];
  const {relativ, zahl} = eingabe;
  if (feld === 'silbe') return noten.map(n => mitSilbe(n, relativ ? klemme(Math.round(singt(n) + zahl), 1, 64) : klemme(Math.round(zahl), 0, 64))).filter((n, i) => n !== noten[i]);
  if (feld === 'pitch') {
    if (relativ) return verschiebe(noten, 0, zahl, laengeTicks);
    const p = klemme(Math.round(zahl), 0, 127);
    return noten.filter(n => n.pitch !== p).map(n => ({...n, pitch: p}));
  }
  if (feld === 'velocity') return relativ ? anschlag(noten, {d: zahl}) : anschlag(noten, {wert: zahl});
  if (feld === 'dauer') {
    const ticks = zahl * ppq / 4;
    if (relativ) return laengeZiehen(noten, ticks, 1, laengeTicks);
    const raus = [];
    for (const n of noten) {
      const ziel = klemme(ticks, 1, Math.max(1, laengeTicks - tickVon(n.start)));
      if (Math.abs(ziel - tickVon(n.duration)) > 1e-9) raus.push({...n, duration: zeitAus(ziel)});
    }
    return raus;
  }
  return [];
}

// ── Kopieren und Einfügen ──────────────────────────────────────────────

/** Eine Ablage aus Noten: Kopien und der früheste Beginn. */
export function ablageAus(noten) {
  if (!noten.length) return null;
  let start = einheiten(noten[0].start);
  for (const n of noten) { const s = einheiten(n.start); if (s < start) start = s; }
  return {noten: noten.map(n => structuredClone(n)), start};
}

/**
 * Wohin die Kopie einer Auswahl gehört (Tick ihrer ersten Note). Ein einzelner Einsatz kommt direkt dahinter. Eine Figur
 * behält ihren Platz im Takt: Sie rückt um das kleinste Fenster aus Raster, Achtel, Viertel und Halber, in dem sie steht,
 * sonst um ganze Takte.
 */
export function doppelStelle(noten, raster, ppq) {
  let von = Infinity, bis = -Infinity, einsatz = true;
  for (const n of noten) {
    const s = tickVon(n.start);
    if (von !== Infinity && s !== von) einsatz = false;
    von = Math.min(von, s); bis = Math.max(bis, s + tickVon(n.duration));
  }
  const r = raster > 0 ? raster : ppq / 4, takt = 4 * ppq;
  if (einsatz) return Math.ceil(bis / r - 1e-9) * r;
  const ende = bis - r / 4;
  for (const w of [r, ppq / 4, ppq / 2, ppq, 2 * ppq]) {
    if (w >= r && w < takt && Math.floor(von / w + 1e-9) * w + w >= ende - 1e-9) return von + w;
  }
  return von + Math.max(1, Math.ceil(ende / takt - 1e-9) - Math.floor(von / takt + 1e-9)) * takt;
}

/**
 * Fügt die Ablage so ein, dass ihr frühester Beginn auf `zielTick` liegt; `null`, wenn sie nicht ins Muster passt.
 * Ohne `spurId` (Trommelansicht) bleibt jede Note in ihrer Spur.
 */
export function einfuegen(ablage, zielTick, {kennung, spurId, laengeTicks}) {
  if (!ablage?.noten.length) return null;
  const versatz = BigInt(Math.round(zielTick)) * SUB - ablage.start, ende = BigInt(Math.round(laengeTicks)) * SUB;
  const setzen = [];
  for (const n of ablage.noten) {
    const s = einheiten(n.start) + versatz;
    if (s < 0n || s >= ende) return null;
    setzen.push({...structuredClone(n), id: kennung(), trackId: spurId ?? n.trackId, start: ausEinheiten(s)});
  }
  return setzen;
}

// ── Auswahl ────────────────────────────────────────────────────────────

/**
 * Die Kennungen der eigenen Noten, die das Rechteck `[t0, t1) × [p0, p1]` berühren. `spurIds` ist eine Spur oder eine
 * Liste (Trommelansicht: alle Zeilen, `p` sind dort Zeilen).
 */
export function rahmenIds(index, spurIds, t0, t1, p0, p1) {
  const raus = [];
  for (const spurId of Array.isArray(spurIds) ? spurIds : [spurIds]) {
    const spur = index.spuren.get(spurId);
    if (!spur) continue;
    for (const i of sichtbareNoten(spur, Math.min(t0, t1), Math.max(t0, t1), Math.min(p0, p1), Math.max(p0, p1))) raus.push(spur.ids[i]);
  }
  return raus;
}

/** Klick ersetzt, Strg schaltet um, Umschalt erweitert vom Anker über Zeit und Ton. */
export function klickAuswahl(menge, anker, id, {strg = false, umschalt = false} = {}, index = null, spurId = null) {
  if (umschalt && anker && index) {
    const a = index.nachId.get(anker), b = index.nachId.get(id);
    if (a && b) {
      const sa = index.spuren.get(a.spur), sb = index.spuren.get(b.spur);
      const ids = rahmenIds(index, spurId, Math.min(sa.start[a.i], sb.start[b.i]), Math.max(sa.ende[a.i], sb.ende[b.i]),
        sa.pitch[a.i], sb.pitch[b.i]);
      return {ids, anker};
    }
  }
  if (strg) {
    const ids = new Set(menge);
    if (ids.has(id)) ids.delete(id); else ids.add(id);
    return {ids: [...ids], anker: ids.has(id) ? id : (ids.has(anker) ? anker : null)};
  }
  return {ids: [id], anker: id};
}

/**
 * Die Nachbarnote in Startreihenfolge (`richtung` ±1) in der Spur der Ausgangsnote; ohne Ausgangsnote die erste ab
 * `abTick` (bei mehreren Spuren die früheste über alle). `spurIds` ist eine Spur oder eine Liste.
 */
export function nachbar(index, spurIds, id, richtung, abTick = 0) {
  const liste = Array.isArray(spurIds) ? spurIds : [spurIds];
  const o = id ? index.nachId.get(id) : null;
  if (o && liste.includes(o.spur)) {
    const spur = index.spuren.get(o.spur);
    return spur.ids[klemme(o.i + richtung, 0, spur.anzahl - 1)];
  }
  let best = null, bestStart = Infinity, letzte = null;
  for (const spurId of liste) {
    const spur = index.spuren.get(spurId);
    if (!spur?.anzahl) continue;
    letzte ??= spur.ids[spur.anzahl - 1];
    for (let i = 0; i < spur.anzahl; i++) {
      if (spur.ende[i] > abTick) { if (spur.start[i] < bestStart) { bestStart = spur.start[i]; best = spur.ids[i]; } break; }
    }
  }
  return best ?? letzte;
}

// ── Ansage ─────────────────────────────────────────────────────────────

/** Ort im Lineal: Takt.Viertel, dahinter das Sechzehntel, wenn es nicht auf dem Viertel liegt. */
export function ortText(tick, ppq = 960) {
  const s = tick / (ppq / 4), takt = Math.floor(s / 16), im = s - takt * 16, viertel = Math.floor(im / 4);
  const rest = im - viertel * 4, kopf = `${takt + 1}.${viertel + 1}`;
  return rest < 1e-6 ? kopf : `${kopf}.${String(+(rest + 1).toFixed(2)).replace('.', ',')}`;
}

/**
 * Der Satz für die Standzeile und `aria-live`: eine Note ausführlich, mehrere als Zahl. `name(note)` (Trommelansicht)
 * nennt das Instrument statt des Tons; `geraet(note)` sagt, ob die Note einer Gerätespur gehört (dann mit Akzent).
 */
export function auswahlText(noten, ppq = 960, {name = null, geraet = null} = {}) {
  if (!noten.length) return '';
  if (noten.length === 1) {
    const n = noten[0];
    const laenge = +(tickVon(n.duration) / (ppq / 4)).toFixed(3);
    const akzent = geraet?.(n) && n.velocity >= 120 ? ' · Akzent' : '';
    return `${name?.(n) ?? notenName(n.pitch)} · Takt ${ortText(tickVon(n.start), ppq)} · Länge ${String(laenge).replace('.', ',')}/16 · Anschlag ${n.velocity}${akzent}`;
  }
  return `${noten.length} Noten gewählt`;
}

// ── An die Rolle hängen ────────────────────────────────────────────────

/**
 * Hängt Zeiger, Tastatur und Kontextmenü an `rolle` (Rückgabe von `erstelleRolle`) und ihre Wurzel.
 * `w` ist der Wirt:
 * - `aktiv()`: darf bearbeitet werden; `werkzeug()`: `zeichnen` | `auswaehlen` | `loeschen`
 * - `aendern(aenderung, text)`: schreibt eine Teiländerung (einmal je Geste); `melde(text)`: Standzeile
 * - `kennung()`: neue Notenkennung; `dauer()`/`dauerSetzen(t)`: Länge neuer Noten in Ticks; `modus()`: Notenmodus
 * - `vorhoeren(pitch, an, silbe)`: mit der Silbe, die dort gesungen wird (0: keine); `geste(laeuft)`; `einsetzen(tick)`: die Einfügemarke
 * - `befehl(name, tick)`: `kopieren`, `einfuegen`, `duplizieren`, `alles`, `rueckgaengig`, `wiederholen`
 * - `kannEinfuegen()`; `quantisieren(ids, raster)` (optional, sonst hier gerechnet); `startpunkt(tick | null)`
 * - `spurWaehlen(trackId)` (optional, Trommelansicht): macht eine andere Zeile zur bearbeiteten, `true` bei Erfolg
 * - `rahmenEl`: das Element des Auswahlrahmens; `menueWirt`: wohin das Kontextmenü gehängt wird
 */
export function bindeGesten(rolle, wurzel, w) {
  const ab = new AbortController();
  const an = {signal: ab.signal};
  let druck = null, ton = null, letzter = null, zug = false;
  const L = () => rolle.rahmen().laengeTicks, ppq = () => rolle.rahmen().ppq;
  const spurId = () => rolle.quelle()?.spurId;
  // Trommelansicht: alle Zeilen sind bearbeitbar, die Zeilenkoordinate steht an Stelle der Tonhöhe.
  const trommel = () => rolle.ansicht?.() === 'trommel';
  const spuren = () => rolle.spuren?.() ?? [spurId()];
  const eigene = ids => { const s = spuren(); return ids.map(id => rolle.note(id)).filter(n => n && s.includes(n.trackId)); };
  const gewaehlt = () => eigene([...rolle.auswahlMenge()]);
  // Vorhören spielt die bearbeitete Stimme; in der Trommelansicht nur deren eigene Zeile auf ihrem Schlagton.
  const hoerbar = v => (!trommel() ? v : rolle.zeileSpur(v) === spurId() ? TROMMEL_TON : -1);
  const tonAn = (v, n = null) => { const p = hoerbar(v); if (ton === p) return; tonAus(); if (p >= 0 && p <= 127) { ton = p; w.vorhoeren?.(p, true, (n && rolle.silbe?.(n)) || 0); } };
  function tonAus() { if (ton !== null) { const p = ton; ton = null; w.vorhoeren?.(p, false); } }
  const rasterOder = () => rolle.rasterTicks() || 0;
  const textArt = () => ({name: trommel() ? n => rolle.zeileName(rolle.zeileVon(n.trackId)) : null,
    geraet: n => !!rolle.geraetArt?.(n.trackId)});
  const meldeAuswahl = () => w.melde?.(auswahlText(gewaehlt(), ppq(), textArt()) || '');
  const zeilenWahl = () => ({zeileVon: t => rolle.zeileVon(t), spurVon: v => rolle.zeileSpur(v), zahl: rolle.rahmen().zeilen});

  function aendern(a, text) {
    if (!a || (!a.weg?.length && !a.setzen?.length)) return false;
    w.aendern(a, text);
    return true;
  }

  // Die Klaviatur spielt den Ton, solange der Zeiger drückt; jeder Ausgang beendet ihn genau einmal.
  function klaviatur(e, pitch) {
    e.preventDefault();
    // Trommelansicht: Der Name wählt seine Stimme und schlägt sie an.
    const spur = trommel() ? rolle.zeileSpur(pitch) : null;
    if (spur && spur !== spurId() && w.spurWaehlen?.(spur)) { tonAus(); ton = TROMMEL_TON; w.vorhoeren?.(ton, true); }
    // Singt die Spur, spielt die Klaviatur die Silbe der gewählten Note, sonst die an der Einfügemarke.
    else tonAn(pitch, rolle.note?.(rolle.anker?.()) ?? {trackId: spurId(), start: {tick: w.einsetzpunkt?.() ?? 0}});
    const c = new AbortController();
    const ende = x => {
      if (x.type.startsWith('pointer') && x.pointerId !== e.pointerId) return;
      tonAus(); c.abort();
    };
    for (const art of ['pointerup', 'pointercancel', 'blur', 'pagehide']) window.addEventListener(art, ende, {signal: c.signal});
  }

  // Vor `ziehe()` angemeldet: Er merkt das Ereignis für `lies()` und nimmt Lineal und Klaviatur heraus.
  wurzel.addEventListener('pointerdown', e => {
    druck = null;
    if (e.button !== 0 || !w.aktiv() || !rolle.quelle()) return;
    if (e.target.closest?.('button,input,select,[role="menu"]')) return;
    const p = rolle.punkt(e.clientX, e.clientY);
    getSelection()?.removeAllRanges();
    if (p.zone === 'tasten') { klaviatur(e, p.pitch); return; }
    if (p.zone !== 'flaeche') return;
    druck = e;
    setTimeout(() => { if (document.activeElement !== wurzel && !wurzel.contains(document.activeElement)) rolle.fokus(); }, 0);
  }, an);

  // Startpunkt im Lineal: Klick rastet auf das Raster, Doppelklick nimmt ihn zurück.
  wurzel.addEventListener('click', e => {
    if (e.button !== 0 || !rolle.quelle()) return;
    const p = rolle.punkt(e.clientX, e.clientY);
    if (p.zone !== 'lineal' || !(p.tick >= 0)) return;
    const r = rasterOder() || ppq() / 4;
    const letzte = Math.max(0, Math.ceil(L() / r) * r - r);
    w.startpunkt?.(klemme(Math.round(p.tick / r) * r, 0, letzte));
  }, an);
  wurzel.addEventListener('dblclick', e => {
    if (rolle.punkt(e.clientX, e.clientY).zone === 'lineal') w.startpunkt?.(null);
  }, an);

  // Zeigerform nach dem, was unter dem Zeiger liegt; einmal je Bild.
  let zeigerBild = 0, zeigerLage = null;
  wurzel.addEventListener('pointermove', e => {
    if (e.buttons) return;
    zeigerLage = [e.clientX, e.clientY];
    if (zeigerBild) return;
    zeigerBild = requestAnimationFrame(() => {
      zeigerBild = 0;
      const p = rolle.punkt(...zeigerLage);
      const t = p.zone === 'flaeche' ? rolle.treffer(p.x, p.y) : {art: p.zone};
      const art = w.werkzeug() === 'loeschen' && (t.art === 'note' || t.art === 'kante') ? 'radieren' : t.art;
      if (wurzel.dataset.zeiger !== art) wurzel.dataset.zeiger = art;
    });
  }, an);

  /** Ein Ton durch das Tonartschloss; Alt lässt ihn frei. */
  const imSchloss = (ton, frei) => { const t = frei ? null : rolle.schloss?.(); return t ? klemme(aufTonart(t, ton), 0, 127) : ton; };

  /** Strg beim Ziehen: Die Noten bleiben liegen, und ihre Kopie geht mit. Die neuen Kennungen gelten für den ganzen Zug. */
  function kopiert(z, neu) {
    if (!z.kopie || !neu.length) return neu;
    if (!z.kopien.length) for (let k = 0; k < z.noten.length; k++) z.kopien.push(w.kennung());
    return alsKopie(z.noten, neu, z.kopien);
  }
  /** Strg und Klick auf eine gewählte Note nimmt sie aus der Auswahl. */
  function waehleUm(z) {
    const a = klickAuswahl(rolle.auswahlMenge(), rolle.anker(), z.t.id, {strg: true}, rolle.index(), spuren());
    rolle.setzeAuswahl(a.ids, a.anker); meldeAuswahl();
  }
  /** Die Kennung der Note unter der Hand: im Kopierzug die ihrer Kopie. */
  const griffId = z => (z.art === 'setzen' ? z.neuId : z.kopie ? z.kopien[z.noten.findIndex(n => n.id === z.t.id)] : z.t.id);

  function berechne(z) {
    const px = rolle.pxJeTick() || 1, raster = rasterOder(), sicht = rolle.sicht();
    const roh = z.dx / px;
    const dT = z.frei || !raster ? Math.round(roh) : Math.round(roh / raster) * raster;
    const dp = -Math.round(z.dy / (sicht?.zeilePx || 20)), rast = z.frei ? 0 : raster || 0;
    if (z.art === 'verschieben') {
      return {weg: [], setzen: kopiert(z, trommel() ? verschiebeZeilen(z.noten, dT, dp, L(), zeilenWahl(), rast)
        : verschiebeTonart(z.noten, dT, dp, L(), z.frei ? null : rolle.schloss?.(), rolle.note(z.t.id)?.pitch ?? z.t.pitch, rast))};
    }
    if (z.art === 'laenge') return {weg: [], setzen: laengeZiehen(z.noten, dT, 1, L())};
    if (z.art === 'anschlag') return {weg: [], setzen: anschlag(z.noten, {d: -Math.round(z.dy / 2)})};
    if (z.art === 'radieren') return {weg: [...z.geloescht], setzen: []};
    if (z.art === 'setzen') {
      const start = z.start;
      let dauer = z.dauer;
      if (z.bewegt) {
        const ende = z.frei || !raster ? Math.round(z.t.tick + roh) : rasten(z.t.tick + roh, raster, 'nah');
        dauer = Math.max(raster || 1, ende - start);
      }
      dauer = klemme(dauer, 1, Math.max(1, L() - start));
      const ziel = trommel() ? {trackId: rolle.zeileSpur(z.t.pitch), pitch: TROMMEL_TON, mode: 'oneShot'}
        : {trackId: spurId(), pitch: imSchloss(z.t.pitch, z.frei), mode: w.modus?.()};
      return {weg: [], setzen: [neueNote({id: z.neuId, tick: start, dauer, ...ziel})]};
    }
    return null;
  }

  /** Der Wert an der Hand: Ton und Stelle, Länge oder Anschlag der gegriffenen Note (`rolle.hand`). */
  function zeigeHand(z, a) {
    if (!z.bewegt || !rolle.hand) return;
    const n = z.art === 'radieren' ? null : a?.setzen.find(x => x.id === griffId(z)) ?? a?.setzen[0];
    const rand = wurzel.getBoundingClientRect(), x = rand.left + TASTE_PX + z.p.x + z.dxSicht, y = rand.top + 24 + z.p.y + z.dySicht;
    if (z.art === 'radieren') { if (z.geloescht.size) rolle.hand(String(z.geloescht.size), z.geloescht.size === 1 ? 'Note weg' : 'Noten weg', x, y); return; }
    if (!n) return;
    const zahl = v => String(Math.round(v * 100) / 100).replace('.', ',');
    const s16 = tickVon(n.start) / (ppq() / 4), stelle = `${Math.floor(s16 / 16) + 1}.${Math.floor(s16 % 16 / 4) + 1}.${zahl(s16 % 4 + 1)}`;
    const lang = `${zahl(tickVon(n.duration) / (ppq() / 4))}/16`, ton = trommel() ? rolle.zeileName?.(rolle.zeileVon(n.trackId)) ?? '' : notenName(n.pitch);
    if (z.art === 'anschlag') rolle.hand(String(n.velocity), 'Anschlag', x, y);
    else if (z.art === 'verschieben') rolle.hand(trommel() ? stelle : ton, `${z.kopie ? 'Kopie · ' : ''}${trommel() ? ton : stelle}`, x, y);
    else rolle.hand(lang, ton, x, y);
  }

  function zeigeRahmen(z) {
    const s = rolle.sicht(), px = rolle.pxJeTick() || 1;
    const t0 = z.t.tick, t1 = z.t.tick + z.dx / px;
    const p0 = z.t.pitch, p1 = z.t.pitch - z.dy / s.zeilePx;
    const ids = rahmenIds(rolle.index(), spuren(), Math.min(t0, t1), Math.max(t0, t1) + 1e-9, Math.floor(Math.min(p0, p1)), Math.ceil(Math.max(p0, p1)));
    const menge = z.strg ? [...new Set([...z.vorher, ...ids])] : ids;
    rolle.setzeAuswahl(menge, z.strg ? z.vorherAnker : ids[0]);
    const r = w.rahmenEl;
    if (r) {
      r.hidden = false;
      const x0 = z.p.x + TASTE_PX, y0 = z.p.y + 24;
      Object.assign(r.style, {left: `${Math.min(x0, x0 + z.dxSicht)}px`, top: `${Math.min(y0, y0 + z.dySicht)}px`,
        width: `${Math.abs(z.dxSicht)}px`, height: `${Math.abs(z.dySicht)}px`});
    }
  }

  ziehe(wurzel, {
    aktiv: () => w.aktiv() && !!rolle.quelle(),
    schwelle: 4, einheit: 1,
    nicht: 'button,input,select,[role="menu"]',
    rollen: {
      element: rolle.rollbereich,
      kanten: () => { const r = wurzel.getBoundingClientRect(); return {links: r.left + TASTE_PX, rechts: r.right, oben: r.top + 24, unten: r.bottom}; },
      tempo: (p, a, b) => p < a + 28 ? -Math.min(600, (a + 28 - p) * 12) : p > b - 28 ? Math.min(600, (p - b + 28) * 12) : 0,
    },
    lies() {
      const e = druck; druck = null;
      if (!e) return null;
      const p = rolle.punkt(e.clientX, e.clientY);
      const t = rolle.treffer(p.x, p.y);
      if (t.art === 'aussen') return null;
      const werkzeug = w.werkzeug(), strg = e.ctrlKey || e.metaKey, umschalt = e.shiftKey;
      const vorher = [...rolle.auswahlMenge()], vorherAnker = rolle.anker();
      const aufNote = t.art === 'note' || t.art === 'kante';
      let art, umwahl = false;
      if (werkzeug === 'loeschen') art = 'radieren';
      else if (aufNote) {
        const anschlagZug = werkzeug === 'zeichnen' && umschalt && !strg;
        // Strg auf einer gewählten Note: Erst das Loslassen ohne Weg nimmt sie heraus, denn gezogen kopiert Strg die Auswahl.
        umwahl = strg && !umschalt && rolle.auswahlMenge().has(t.id);
        if (!umwahl && (!rolle.auswahlMenge().has(t.id) || strg || (umschalt && !anschlagZug))) {
          const a = klickAuswahl(rolle.auswahlMenge(), rolle.anker(), t.id, {strg, umschalt: umschalt && !anschlagZug}, rolle.index(), spuren());
          rolle.setzeAuswahl(a.ids, a.anker);
        }
        art = anschlagZug ? 'anschlag' : t.art === 'kante' ? 'laenge' : 'verschieben';
      } else art = werkzeug === 'auswaehlen' || strg || umschalt ? 'rahmen' : 'setzen';
      const raster = rasterOder();
      const einsetz = klemme(rasten(t.tick, raster, 'ab'), 0, Math.max(0, L() - (raster || 1)));
      w.einsetzen?.(einsetz);
      const z = {art, p, t, vorher, vorherAnker, strg, umschalt, umwahl, kopie: false, kopien: [], dx: 0, dy: 0, dxSicht: 0, dySicht: 0, frei: false,
        bewegt: false, geloescht: new Set(art === 'radieren' && aufNote ? [t.id] : []),
        noten: art === 'setzen' || art === 'rahmen' || art === 'radieren' ? [] : gewaehlt()};
      if (art === 'setzen') {
        // Ein Trommelschlag ist ein Schritt lang, sonst die zuletzt gezogene Länge.
        z.neuId = w.kennung(); z.start = einsetz; z.dauer = trommel() ? ppq() / 4 : w.dauer?.() || raster || ppq() / 4;
        if (z.start >= L()) return null;
        z.frei = e.altKey; tonAn(trommel() ? t.pitch : imSchloss(t.pitch, z.frei), {trackId: spurId(), start: {tick: z.start}});
      } else if (art === 'verschieben' || art === 'laenge') tonAn(trommel() ? t.pitch : rolle.note(t.id)?.pitch ?? -1, rolle.note(t.id));
      zug = true; w.geste?.(true);
      if (art === 'radieren') rolle.vorschau({weg: [...z.geloescht], setzen: []});
      return z;
    },
    bewege(z, dx, dy, e) {
      const neu = {...z, dx, dy, frei: !!e?.altKey, kopie: z.art === 'verschieben' && !!(e?.ctrlKey || e?.metaKey), bewegt: true};
      if (e && 'clientX' in e) { neu.dxSicht = e.clientX - (z.p.x + wurzel.getBoundingClientRect().left + TASTE_PX); neu.dySicht = e.clientY - (z.p.y + wurzel.getBoundingClientRect().top + 24); }
      if (z.art === 'radieren' && e && 'clientX' in e) {
        const p = rolle.punkt(e.clientX, e.clientY);
        const t = rolle.treffer(p.x, p.y);
        if (t.art === 'note' || t.art === 'kante') z.geloescht.add(t.id);
      }
      return neu;
    },
    vorschau(z, laeuft, info) {
      if (info?.abgebrochen) {
        tonAus(); letzter = null; rolle.vorschau(null); rolle.hand?.();
        if (w.rahmenEl) w.rahmenEl.hidden = true;
        rolle.setzeAuswahl(z.vorher, z.vorherAnker);
        zug = false; w.geste?.(false);
        return;
      }
      if (z.art === 'rahmen') { zeigeRahmen(z); return; }
      letzter = z;
      if (z.art === 'verschieben' && z.noten.length && !trommel()) {
        const a = rolle.note(z.t.id);
        if (a) tonAn(imSchloss(klemme(a.pitch - Math.round(z.dy / (rolle.sicht()?.zeilePx || 20)), 0, 127), z.frei || Math.abs(z.dy) < (rolle.sicht()?.zeilePx || 20) / 2), a);
      }
      rolle.vorschau(() => { if (!letzter) return null; const a = berechne(letzter); zeigeHand(letzter, a); return a; });
    },
    ablegen(z, info) {
      rolle.fokus();
      tonAus(); letzter = null; rolle.hand?.();
      if (w.rahmenEl) w.rahmenEl.hidden = true;
      rolle.vorschau(null);
      zug = false; w.geste?.(false);
      if (z.art === 'rahmen') {
        if (!info.bewegt && !z.strg) rolle.setzeAuswahl([]);
        meldeAuswahl();
      } else if (!info.bewegt) {
        if (z.art === 'setzen') {
          const a = berechne(z);
          if (aendern(a, 'Note gesetzt')) rolle.setzeAuswahl([z.neuId], z.neuId);
        } else if (z.art === 'radieren') {
          aendern({weg: [...z.geloescht], setzen: []}, z.geloescht.size ? 'Note radiert' : '');
        } else if (z.umwahl) waehleUm(z);
        else if (!z.strg && !z.umschalt) { rolle.setzeAuswahl([z.t.id], z.t.id); meldeAuswahl(); }
        else meldeAuswahl();
      } else {
        const a = berechne(z);
        // Die Hand zittert beim Klicken über die Schwelle und kommt auf keine neue Stelle: Das bleibt der Klick.
        if (z.umwahl && !a?.setzen.length) { waehleUm(z); return; }
        if (z.art === 'setzen' && a?.setzen[0]) { w.dauerSetzen?.(tickVon(a.setzen[0].duration)); }
        const text = {setzen: 'Note gesetzt', verschieben: z.kopie ? 'Kopiert' : 'Verschoben', laenge: 'Länge geändert', anschlag: 'Anschlag geändert', radieren: 'Radiert'}[z.art];
        aendern(a, text);
        if (z.art === 'setzen' && a?.setzen[0]) rolle.setzeAuswahl([z.neuId], z.neuId);
        if (z.kopie && a?.setzen.length) rolle.setzeAuswahl(a.setzen.map(n => n.id), griffId(z));
      }
    },
  });

  // ── Tastatur ──
  function quantisiereAuswahl() {
    const ids = [...rolle.auswahlMenge()];
    const noten = ids.length ? gewaehlt() : eigeneAlle();
    const raster = rasterOder() || ppq() / 4;
    if (w.quantisieren) { w.quantisieren(noten.map(n => n.id), raster); return; }
    const setzen = quantisiere(noten, raster, L());
    if (!aendern({weg: [], setzen}, `Quantisiert auf ${raster} Ticks`)) w.melde?.('Schon auf dem Raster');
  }
  function eigeneAlle() {
    return spuren().flatMap(id => rolle.index().spuren.get(id)?.noten ?? []);
  }
  function neueAmEinsetzpunkt() {
    const anker = rolle.note(rolle.anker());
    const s = rolle.sicht();
    const start = w.einsetzpunkt?.() ?? 0, raster = rasterOder();
    if (start >= L()) return;
    const id = w.kennung();
    let note;
    if (trommel()) {
      // Trommelansicht: in die Zeile der gewählten Note, sonst in die Zeile der bearbeiteten Spur.
      const trackId = anker && spuren().includes(anker.trackId) ? anker.trackId : spurId();
      note = neueNote({id, trackId, tick: start, pitch: TROMMEL_TON, dauer: klemme(ppq() / 4, 1, Math.max(1, L() - start)), mode: 'oneShot'});
    } else {
      const pitch = anker?.pitch ?? Math.round((s?.oben ?? 60) - (s ? s.hoehe / s.zeilePx / 2 : 0));
      const dauer = klemme(w.dauer?.() || raster || ppq() / 4, 1, Math.max(1, L() - start));
      note = neueNote({id, trackId: spurId(), tick: start, pitch, dauer, mode: w.modus?.()});
    }
    if (aendern({weg: [], setzen: [note]}, 'Note gesetzt')) rolle.setzeAuswahl([id], id);
  }
  wurzel.addEventListener('keydown', e => {
    if (e.target.closest?.('input,select,textarea,[contenteditable],[role="menu"]')) return;
    if (zug || !w.aktiv() || !rolle.quelle()) return;
    const mod = e.ctrlKey || e.metaKey, k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const halt = () => { e.preventDefault(); e.stopImmediatePropagation(); };
    if (mod && ['z', 'y', 'a', 'c', 'v', 'd'].includes(k)) {
      halt();
      const name = {a: 'alles', c: 'kopieren', v: 'einfuegen', d: 'duplizieren'}[k] ?? (k === 'y' || e.shiftKey ? 'wiederholen' : 'rueckgaengig');
      w.befehl(name);
      return;
    }
    if (mod) return;
    if (e.key === 'Escape') {
      if (rolle.auswahlMenge().size) { halt(); rolle.setzeAuswahl([]); w.melde?.('Auswahl aufgehoben'); }
      return;
    }
    if (e.key === 'Delete' || e.key === 'Backspace') {
      halt();
      const ids = gewaehlt().map(n => n.id);
      if (ids.length) aendern({weg: ids, setzen: []}, `${ids.length === 1 ? 'Note' : `${ids.length} Noten`} entfernt`);
      return;
    }
    if (k === 'q' && !e.altKey) { halt(); quantisiereAuswahl(); return; }
    // W, E, R wählen das Werkzeug: nur mit dem Fokus in der Rolle; die Ziffern gehören im Studio den Mustern.
    const werkzeug = !e.altKey && !e.shiftKey ? WERKZEUG_TASTEN[k] : undefined;
    if (werkzeug && w.werkzeugSetzen) { halt(); w.werkzeugSetzen(werkzeug); return; }
    // X Akzent, B Gleiten: nur Noten von Gerätespuren; die Regeln rechnet der Wirt mit `geraet-noten.js`.
    if ((k === 'x' || k === 'b') && !e.altKey && !e.shiftKey) { halt(); geraetTat(k === 'x' ? 'akzent' : 'gleiten'); return; }
    if (e.key === 'Enter') { halt(); neueAmEinsetzpunkt(); return; }
    if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) { halt(); oeffneMenueAnAuswahl(); return; }
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) return;
    halt();
    const auswahl = gewaehlt();
    const waagerecht = e.key === 'ArrowLeft' || e.key === 'ArrowRight';
    const richtung = e.key === 'ArrowRight' || e.key === 'ArrowUp' ? 1 : -1;
    if (!auswahl.length || (e.altKey && waagerecht)) {
      const id = nachbar(rolle.index(), spuren(), auswahl.length ? rolle.anker() : null, richtung, rolle.sicht()?.tick ?? 0);
      if (id) { rolle.setzeAuswahl([id], id); const n = rolle.note(id); rolle.zeigeTick(tickVon(n.start)); meldeAuswahl(); }
      return;
    }
    const raster = rasterOder() || ppq() / 4;
    if (waagerecht) {
      const setzen = e.shiftKey ? laengeZiehen(auswahl, richtung * raster, 1, L()) : verschiebe(auswahl, richtung * raster, 0, L(), raster);
      if (!setzen.length && !e.shiftKey) { w.melde(richtung > 0 ? 'Am Musterende ist kein ganzer Schritt mehr frei' : 'Schon am Anfang'); return; }
      aendern({weg: [], setzen}, e.shiftKey ? 'Länge geändert' : 'Verschoben');
    } else if (trommel()) {
      aendern({weg: [], setzen: verschiebeZeilen(auswahl, 0, richtung, L(), zeilenWahl())}, 'Verschoben');
    } else {
      aendern({weg: [], setzen: verschiebe(auswahl, 0, richtung * (e.shiftKey ? 12 : 1), L())}, 'Verschoben');
    }
  }, {...an, capture: true});

  /** Akzent oder Gleiten der gewählten Gerätenoten; ohne Gerätenote ein Satz statt einer Änderung. */
  function geraetTat(art) {
    const ids = gewaehlt().filter(n => rolle.geraetArt?.(n.trackId)).map(n => n.id);
    if (!ids.length) {
      w.melde?.(gewaehlt().length ? 'Akzent und Gleiten gibt es für Spuren eines Beatgeräts'
        : 'Keine Note gewählt – zuerst eine Note wählen');
      return;
    }
    if (art === 'gleiten' && ids.every(id => rolle.geraetArt(rolle.note(id).trackId) !== 'acid')) {
      w.melde?.('Gleiten gibt es für Charon und Lethe');
      return;
    }
    w.geraetTat?.(art, ids);
  }

  // ── Kontextmenü (statt Löschen per Rechtsklick) ──
  const menue = document.createElement('div');
  menue.className = 'rolle-menue';
  menue.setAttribute('role', 'menu');
  menue.setAttribute('aria-label', 'Noten');
  menue.hidden = true;
  (w.menueWirt ?? wurzel.parentElement ?? wurzel).append(menue);
  let menueAb = null, menueTick = 0;
  const EINTRAEGE = [
    ['entfernen', 'Entfernen', 'Entf'], ['kopieren', 'Kopieren', 'Strg+C'], ['duplizieren', 'Duplizieren', 'Strg+D'],
    ['einfuegen', 'Hier einfügen', 'Strg+V'], ['quantisieren', 'Quantisieren', 'Q'], ['akzent', 'Akzent', 'X'],
    ['gleiten', 'Gleiten', 'B'], ['alles', 'Alles wählen', 'Strg+A'],
  ];
  const menueKnoepfe = new Map();
  for (const [id, text, taste] of EINTRAEGE) {
    const k = document.createElement('button');
    k.type = 'button'; k.setAttribute('role', 'menuitem'); k.tabIndex = -1; k.dataset.eintrag = id;
    const name = document.createElement('span'); name.textContent = text;
    const kurz = document.createElement('kbd'); kurz.textContent = tasten(taste);
    k.append(name, kurz);
    k.addEventListener('click', () => { schliesseMenue(true); fuehreAus(id); });
    menue.append(k); menueKnoepfe.set(id, k);
  }
  function fuehreAus(id) {
    if (id === 'entfernen') { const ids = gewaehlt().map(n => n.id); aendern({weg: ids, setzen: []}, `${ids.length === 1 ? 'Note' : `${ids.length} Noten`} entfernt`); }
    else if (id === 'quantisieren') quantisiereAuswahl();
    else if (id === 'akzent' || id === 'gleiten') geraetTat(id);
    else w.befehl(id, menueTick);
  }
  function oeffneMenue(clientX, clientY) {
    const leer = !rolle.auswahlMenge().size;
    for (const id of ['entfernen', 'kopieren', 'duplizieren']) menueKnoepfe.get(id).disabled = leer;
    menueKnoepfe.get('einfuegen').disabled = !w.kannEinfuegen?.();
    // Akzent und Gleiten nur, wenn die Auswahl Noten eines Beatgeräts trägt (Gleiten: Charon).
    const arten = new Set(gewaehlt().map(n => rolle.geraetArt?.(n.trackId)).filter(Boolean));
    menueKnoepfe.get('akzent').disabled = !arten.size;
    menueKnoepfe.get('gleiten').disabled = !arten.has('acid');
    menue.hidden = false;
    // Fest am Fenster; liegt ein Vorfahr mit eigenem Bezugsrahmen dazwischen, rechnet `offsetParent` ihn heraus.
    const rand = menue.offsetParent ? menue.offsetParent.getBoundingClientRect() : {left: 0, top: 0};
    const b = menue.offsetWidth, h = menue.offsetHeight;
    const x = klemme(clientX, 0, window.innerWidth - b - 4), y = klemme(clientY, 0, window.innerHeight - h - 4);
    menue.style.left = `${x - rand.left}px`; menue.style.top = `${y - rand.top}px`;
    menueAb = new AbortController();
    document.addEventListener('pointerdown', e => { if (!menue.contains(e.target)) schliesseMenue(false); }, {capture: true, signal: menueAb.signal});
    window.addEventListener('blur', () => schliesseMenue(false), {signal: menueAb.signal});
    [...menueKnoepfe.values()].find(k => !k.disabled)?.focus();
  }
  function schliesseMenue(fokus) {
    if (menue.hidden) return;
    menue.hidden = true; menueAb?.abort(); menueAb = null;
    if (fokus) rolle.fokus();
  }
  function oeffneMenueAnAuswahl() {
    const n = rolle.note(rolle.anker()) ?? gewaehlt()[0];
    const rand = wurzel.getBoundingClientRect(), s = rolle.sicht();
    let x = rand.left + TASTE_PX + 8, y = rand.top + 32;
    if (n && s) {
      x = rand.left + TASTE_PX + Math.max(0, (tickVon(n.start) - s.tick) * rolle.pxJeTick()) + 8;
      y = rand.top + 24 + Math.max(0, (s.oben - (trommel() ? rolle.zeileVon(n.trackId) : n.pitch)) * s.zeilePx);
      menueTick = tickVon(n.start);
    }
    oeffneMenue(x, y);
  }
  menue.addEventListener('keydown', e => {
    const knoepfe = [...menueKnoepfe.values()].filter(k => !k.disabled);
    const i = knoepfe.indexOf(document.activeElement);
    const ziel = {ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: knoepfe.length - 1}[e.key];
    if (ziel !== undefined) { e.preventDefault(); knoepfe[(ziel + knoepfe.length) % knoepfe.length]?.focus(); return; }
    if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); e.stopPropagation(); schliesseMenue(true); }
  }, an);
  wurzel.addEventListener('contextmenu', e => {
    e.preventDefault();
    if (!w.aktiv() || !rolle.quelle()) return;
    const p = rolle.punkt(e.clientX, e.clientY);
    if (p.zone !== 'flaeche') return;
    const t = rolle.treffer(p.x, p.y);
    if ((t.art === 'note' || t.art === 'kante') && !rolle.auswahlMenge().has(t.id)) rolle.setzeAuswahl([t.id], t.id);
    menueTick = klemme(rasten(p.tick, rasterOder(), 'ab'), 0, Math.max(0, L() - 1));
    w.einsetzen?.(menueTick);
    meldeAuswahl();
    oeffneMenue(e.clientX, e.clientY);
  }, an);

  return {
    menue,
    quantisiere: quantisiereAuswahl,
    oeffneMenue: oeffneMenueAnAuswahl,
    zerstoere() { tonAus(); schliesseMenue(false); ab.abort(); menue.remove(); },
  };
}
