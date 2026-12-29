// Die Harmonie eines Musters: lesen, welcher Akkord in einem Takt klingt, und ihn durch einen anderen ersetzen.
//
// Ein Akkord ist `{ stufe, art }` (leitereigen, `akkordAufStufe`) oder `{ toene }`, mit `lose` in jeder Oktave.
import { tickVon } from './geraet-noten.js';
import { silbeVon, silbenReihe } from './noten-silbe.js';
import { akkordAufStufe, klasse, stufeVon, tonartKlassen, traegtTonart } from './tonart.js';

const VIERTEL = 960, TAKT = 3840;
/** So früh vor der Eins gehört ein Ton schon zum neuen Takt. */
const VORGRIFF = 48;
/** Ragt ein Ton höchstens so weit über eine Taktgrenze, ist das ein Vorgriff oder ein Ausklang: Er gehört ganz auf seine längere Seite. */
const RAND = VIERTEL;
/** Töne, die so dicht beieinander anschlagen, sind ein Griff. */
const GRIFF_TICKS = 30;
/** Ab hier gilt ein Ton als lang: ein Achtel, das in den nächsten bindet, noch nicht. */
const LANG = 600;
/** Unter diesem Ton (C3) trägt eine Stimme den Akkord. */
const TIEF = 48;
const BASS_AB = 27, BASS_BIS = 39;
/** Unter E2 wird ein Griff Matsch: Tiefer geht nur sein Grundton, bis C2, und nur mit einer Quinte Luft darüber. */
const GRIFF_AB = 40, FUSS_AB = 36;

const umlauf = (x) => ((x % 12) + 12) % 12, umStufe = (x) => ((x % 7) + 7) % 7;
const summe = (l) => l.reduce((a, b) => a + b, 0);

// ── Akkorde ───────────────────────────────────────────────────────────────────────────────────────────────────────────

export function akkordToene(tonart, a, lage = TIEF) {
  if (!a.toene) return akkordAufStufe(tonart, a.stufe, a.art, lage);
  const hebe = a.lose ? 12 * Math.ceil((lage - a.toene[0]) / 12) : 0;
  return a.toene.map((t) => t + hebe);
}
/** Die Tonklassen in Akkordfolge: zuerst der Grundton, dann Terz oder Vorhalt, Quinte, Farbe. */
export const akkordKlassen = (tonart, a) => [...new Set(akkordToene(tonart, a).map(klasse))];
/** Derselbe Akkord, gleich in welcher Lage und wie er benannt ist? */
export function gleicherAkkord(tonart, a, b) {
  if (!a || !b) return false;
  const x = akkordKlassen(tonart, a), y = akkordKlassen(tonart, b);
  return x[0] === y[0] && x.length === y.length && x.every((k) => y.includes(k));
}

/** Die Leiter, wie sie unter diesem Akkord klingt: Ein fremder Akkordton ersetzt seinen Nachbarn, zuerst den einen Halbton tiefer (E-Dur in
 * a-Moll: Gis statt G). */
export function ortsleiter(tonart, a) {
  const leiter = [...tonartKlassen(tonart)], im = akkordKlassen(tonart, a);
  for (const k of im) {
    if (leiter.includes(k)) continue;
    const nachbar = [umlauf(k - 1), umlauf(k + 1)].map((n) => (im.includes(n) ? -1 : leiter.indexOf(n))).find((i) => i >= 0);
    if (nachbar === undefined) leiter.push(k); else leiter[nachbar] = k;
  }
  return [...new Set(leiter)].sort((x, y) => x - y);
}

// ── Stimmen ───────────────────────────────────────────────────────────────────────────────────────────────────────────

const start = (n) => tickVon(n.start), dauer = (n) => Math.max(1, tickVon(n.duration)), ende = (n) => start(n) + dauer(n);

/** Anschläge, die zusammen kommen, als Gruppen; `liste` ist nach Beginn geordnet, jede Gruppe steigt an. */
function griffe(liste, von = start, ton = (n) => n.pitch) {
  const aus = [];
  for (const x of liste) { const g = aus.at(-1); if (g && von(x) - von(g[0]) <= GRIFF_TICKS) g.push(x); else aus.push([x]); }
  return aus.map((g) => g.sort((a, b) => ton(a) - ton(b)));
}
/** Klingen in der Gruppe verschiedene Töne? Eine Oktave ist noch kein Griff, sondern eine verdoppelte Linie. */
const istGriff = (toene) => toene.some((t) => klasse(t) !== klasse(toene[0]));

/** Der Grundton eines Basses je Takt: die Tonklasse, die am längsten klingt. */
function grundtoene(noten) {
  const jeTakt = new Map();
  for (const n of noten) {
    const t = Math.floor((start(n) + VORGRIFF) / TAKT);
    if (!jeTakt.has(t)) jeTakt.set(t, new Array(12).fill(0));
    jeTakt.get(t)[klasse(n.pitch)] += dauer(n);
  }
  return [...jeTakt.values()].map((g) => g.indexOf(Math.max(...g)));
}

/**
 * Die Tonspuren eines Musters mit ihrer Aufgabe: `[{ id, noten, bass, steht, umfang, tief }]`. Schlagspuren und Klangschleifen auf einer
 * einzigen Taste fehlen: Ein anderer Ton verstimmte sie. Eine gesungene Zeile gehört dazu (`traegtTonart`).
 */
export function tonstimmen(spuren, noten, umfangVon = () => [0, 127]) {
  const je = new Map();
  for (const n of noten) { if (!je.has(n.trackId)) je.set(n.trackId, []); je.get(n.trackId).push(n); }
  return spuren.filter((s) => s && je.has(s.id) && traegtTonart(s, je.get(s.id))).map((s) => {
    const eigene = je.get(s.id).sort((a, b) => start(a) - start(b) || a.pitch - b.pitch), i = s.content.instrument;
    if (i.sampleSourceId && i.name !== 'slicepoly' && eigene.every((n) => n.pitch === eigene[0].pitch)) return null;
    const gruppen = griffe(eigene).map((g) => g.map((n) => n.pitch)), unten = gruppen.map((g) => g[0]).sort((a, b) => a - b);
    // Eine tiefe Männerstimme ist kein Bass: Sie ginge sonst nicht mit, wo der Bass hält.
    const linie = gruppen.filter(istGriff).length < 0.3 * gruppen.length, bass = unten[unten.length >> 1] < TIEF && linie && !eigene.some((n) => n.silbe > 0);
    const grund = bass ? grundtoene(eigene) : [], oft = Math.max(0, ...grund.map((k) => grund.filter((x) => x === k).length));
    const steht = bass && (grund.length > 1 ? oft >= 0.9 * grund.length : new Set(unten.map(klasse)).size === 1);
    return { id: s.id, noten: eigene, linie, bass, steht, umfang: umfangVon(s.id), tief: unten[0] };
  }).filter(Boolean);
}

// ── Lesen ─────────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Was von einer Note zwischen `von` und `bis` zählt, in Ticks: weder der Ausklang aus dem Takt davor noch der Vorgriff auf den nächsten. */
function anteil(n, von, bis) {
  const a = start(n), e = ende(n), drin = Math.min(bis, e) - Math.max(von, a);
  return drin <= 0 || (drin <= RAND && drin < Math.max(von - a, e - bis)) ? 0 : drin;
}

/** Der tiefste Ton je Augenblick, als Gewicht je Tonklasse, und ob überhaupt zwei verschiedene Töne zusammen klingen. */
function untersterTon(stuecke) {
  const grenzen = [...new Set(stuecke.flatMap((s) => [s.von, s.bis]))].sort((a, b) => a - b), unten = new Array(12).fill(0);
  let zusammen = 0;
  for (let i = 0; i + 1 < grenzen.length; i++) {
    const da = stuecke.filter((s) => s.von <= grenzen[i] && s.bis > grenzen[i]);
    if (!da.length) continue;
    unten[klasse(Math.min(...da.map((s) => s.ton)))] += grenzen[i + 1] - grenzen[i];
    if (new Set(da.map((s) => klasse(s.ton))).size > 1) zusammen += grenzen[i + 1] - grenzen[i];
  }
  return { unten, zusammen };
}

/** Was gelesen werden kann, samt Abzug: Dreiklänge der Tonart zuerst, dann ihre Farben, dazu Dur auf der fünften Stufe (E in a-Moll) und
 * zuletzt fremde Dreiklänge (B-Dur in a-Moll). */
let wahlVon = null, wahl = null;
function leseWahl(tonart) {
  if (wahlVon?.grundton === tonart.grundton && wahlVon.leiter === tonart.leiter) return wahl;
  const l = [], leiter = tonartKlassen(tonart);
  const dazu = (a, abzug) => { const im = akkordKlassen(tonart, a); if (!l.some((x) => x.im[0] === im[0] && x.im.length === im.length && x.im.every((k) => im.includes(k)))) l.push({ a, im, abzug }); };
  for (const [art, abzug] of [[3, 0], [7, 0.08], [9, 0.08], [4, 0.12]]) for (let stufe = 0; stufe < 7; stufe++) dazu({ stufe, art }, abzug);
  dazu({ stufe: 4, art: 8 }, 0);
  for (const terz of [4, 3]) for (let g = 0; g < 12; g++) {
    const toene = [0, terz, 7].map((h) => TIEF + g + h);
    dazu({ toene, lose: true }, 0.1 + 0.04 * toene.filter((t) => !leiter.includes(klasse(t))).length);
  }
  wahlVon = tonart; wahl = l;
  return l;
}

/**
 * Welcher Akkord klingt zwischen `von` und `bis`? Ein Akkord mit `sicher` oder null, wenn nichts klingt oder nichts passt. `sicher` heißt,
 * Grundton und Terz (oder Vorhalt) klingen wirklich; sonst ist es eine Vermutung aus der Tonart.
 */
export function akkordLesen(stimmen, von, bis, tonart) {
  const stuecke = [], fest = [];
  for (const s of stimmen) for (const n of s.noten) {
    if (start(n) >= bis) break;
    const d = anteil(n, von, bis);
    if (d > 0) (s.steht ? fest : stuecke).push({ von: Math.max(von, start(n)), bis: Math.min(bis, ende(n)), ton: n.pitch, d, bass: s.bass });
  }
  if (!stuecke.length && !fest.length) return null;
  // Ein stehender Bass unter Griffen ist ein Orgelpunkt: Er zählt kaum, den Grundton nennt der unterste Ton der Griffe.
  const oben = untersterTon(stuecke), griffe = oben.zusammen >= VIERTEL / 4;
  const gewicht = new Array(12).fill(0);
  for (const s of stuecke) gewicht[klasse(s.ton)] += s.d * (s.bass ? 2 : 1);
  for (const s of fest) gewicht[klasse(s.ton)] += s.d * (griffe ? 0.25 : 2);
  const wandernd = stuecke.filter((s) => s.bass), traeger = wandernd.length ? wandernd : griffe ? null : fest.length ? fest : null;
  const grund = traeger ? new Array(12).fill(0) : oben.unten;
  if (traeger) for (const s of traeger) grund[klasse(s.ton)] += s.d;
  const alle = summe(gewicht), unten = summe(grund), p = gewicht.map((x) => x / alle), b = grund.map((x) => (unten ? x / unten : 0));
  let best = null;
  for (const { a, im, abzug } of leseWahl(tonart)) {
    // Eine Farbe ist mehr als ein Vorbeigehton: Ihr Ton macht ein Achtel des Klangs aus, Grundton und Terz klingen wirklich.
    if (abzug && a.art && (p[im[0]] < 0.08 || p[im[1]] < 0.04 || p[im[a.art === 4 ? 1 : 3]] < 0.12)) continue;
    const drin = summe(im.map((k) => p[k])), fehlt = im.filter((k) => p[k] < 0.04).length;
    const punkte = 1.6 * drin - 0.15 * fehlt + 0.25 * b[im[0]] + 0.05 * p[im[0]] - 2 * Math.max(0, 0.1 - p[im[0]]) - abzug;
    if (!best || punkte > best.punkte + 1e-9) best = { a, punkte, drin, sicher: p[im[0]] >= 0.04 && p[im[1]] >= 0.04 };
  }
  return best.drin < 0.55 ? null : { ...best.a, sicher: best.sicher };
}

/** Liegt ein Ton über diese Grenze? Dann gehört beides zu einem Akkord. */
export const liegtUeber = (stimmen, grenze) => stimmen.some((s) => s.noten.some((n) => grenze - start(n) > RAND && ende(n) - grenze > RAND));
/** Hält der Bass, bleibt der stehende liegen, sonst jeder; ein Männerchor in Grundtönen geht neben einem stehenden Bass trotzdem mit. */
const bleibtLiegen = (stimmen, s) => s.bass && (s.steht || !stimmen.some((x) => x.steht));
/** Die Stimmen, die ein Tausch zwischen `von` und `bis` anfasst. */
export const mitspieler = (stimmen, von, bis, haelt = false) => stimmen.filter((s) => !(haelt && bleibtLiegen(stimmen, s)) && s.noten.some((n) => anteil(n, von, bis) > 0));

/** Was auf der Eins eines Abschnitts anschlägt, je Spur ein Griff oder Ton: zum Anhören im Stand. Eine gesungene Zeile nennt dazu ihre `silbe`. */
export function anklang(noten, von, bis) {
  const je = new Map();
  for (const n of noten) if (anteil(n, von, bis) > 0 && start(n) < von + VIERTEL) { if (!je.has(n.trackId)) je.set(n.trackId, []); je.get(n.trackId).push(n); }
  return [...je].map(([spur, l]) => {
    const g = griffe(l.sort((a, b) => start(a) - start(b)))[0], silbe = silbeVon(g[0], silbenReihe(noten, spur));
    return { spur, toene: [...new Set(g.map((n) => n.pitch))], staerke: Math.max(...g.map((n) => n.velocity)), ...(silbe ? { silbe } : {}) };
  });
}

/** Die eingefrorenen Tonspuren eines Musters: Sie klingen aus einer Datei, ihre Noten liegen im Vermerk des Einfrierens. */
export function eingefroreneSpuren(projekt, muster) {
  return (projekt?.sources ?? []).filter((q) => q.origin?.operation === 'seqFreeze').map((q) => q.origin.parameters?.editSource).filter((v) => v?.pattern?.id === muster)
    .flatMap((v) => (v.tracks ?? []).filter((t) => traegtTonart(t, v.pattern.notes) && v.pattern.notes.some((n) => n.trackId === t.id))).map((t) => t.name);
}

/** Passt kein Akkord, trägt der längste Ton: im Bass, sonst insgesamt. Der Akkord steht dann auf seiner Stufe. */
function aufGrundton(stimmen, von, bis, tonart) {
  const g = new Array(12).fill(0), baesse = stimmen.filter((s) => s.bass && s.noten.some((n) => anteil(n, von, bis) > 0));
  for (const s of baesse.length ? baesse : stimmen) for (const n of s.noten) g[klasse(n.pitch)] += anteil(n, von, bis);
  return summe(g) ? { stufe: umStufe(stufeVon(tonart, g.indexOf(Math.max(...g))).stufe), art: 3 } : null;
}

// ── Umsetzen ──────────────────────────────────────────────────────────────────────────────────────────────────────────

/** In den Umfang, in ganzen Oktaven. */
function herein(ton, [tief, hoch]) {
  while (ton > hoch) ton -= 12;
  while (ton < tief) ton += 12;
  return ton > hoch ? hoch : ton;
}

/** Der Bass behält die Funktion jedes Tons: Grundton, Quinte und Oktave gehen mit, ein Durchgang bleibt dieselbe Stufe über dem Grundton. */
export function bassUmsetzen(toene, alt, neu, tonart, [unten, hoch] = [BASS_AB, 127]) {
  const A = akkordKlassen(tonart, alt), N = akkordKlassen(tonart, neu);
  const ueber = (leiter, grund) => leiter.map((k) => umlauf(k - grund)).sort((x, y) => x - y);
  const lA = ueber(ortsleiter(tonart, alt), A[0]), lN = ueber(ortsleiter(tonart, neu), N[0]);
  let weg = umlauf(N[0] - A[0]); if (weg > 6) weg -= 12;
  const gruende = toene.filter((t) => klasse(t) === A[0]), tiefster = Math.min(...(gruende.length ? gruende : toene));
  if (tiefster + weg < unten) weg += 12; else if (tiefster <= BASS_BIS && tiefster + weg > BASS_BIS && tiefster + weg - 12 >= unten) weg -= 12;
  return toene.map((t) => {
    const halb = umlauf(klasse(t) - A[0]), grund = t - halb + weg, im = A.indexOf(klasse(t));
    if (im >= 0 && im < N.length) return herein(grund + umlauf(N[im] - N[0]), [unten, hoch]);
    // Eine Farbe, die der neue Akkord nicht hat, geht auf seinen nächsten Ton: Ein liegendes F bleibt unter f-Moll liegen.
    if (im >= 0) return herein([0, -1, 1, -2, 2, -3, 3].map((d) => t + d).find((x) => N.includes(klasse(x))) ?? t, [unten, hoch]);
    let j = lA.length - 1; while (j > 0 && lA[j] > halb) j -= 1;
    return herein(grund + Math.min(11, lN[Math.min(j, lN.length - 1)] + halb - lA[j]), [unten, hoch]);
  });
}

/**
 * Ein Griff auf dem kürzesten Weg in den neuen Akkord: Gemeinsame Töne bleiben, keine Stimme kreuzt, Grundton und Terz fehlen nicht, die Terz
 * steht nur einmal da. `toene` steigt an; `vorher` ist der Griff davor, `oben` eine schon gesetzte Oberstimme, `meide` sind Töne derselben
 * Spur, die dazu klingen. `fuss`: Der unterste Ton soll der Grundton sein, wenn der Weg kurz ist.
 */
export function griffUmsetzen(toene, neu, tonart, { umfang: [tief, hoch] = [0, 127], vorher = null, oben = null, meide = [], fuss = false, bassDa = false, leer = false } = {}) {
  const N = akkordKlassen(tonart, neu), n = toene.length, klang = leer ? [N[0], N[2]] : N;
  const fehlt = N.map((k, i) => (leer ? (i === 1 ? 0 : 8) : i === 2 ? 2 : i === 0 ? (bassDa ? 4 : 14) : 8));
  for (const weit of [7, 12]) {
    const wahl = toene.map((t, i) => {
      if (oben !== null && i === n - 1) return [oben];
      const l = [];
      for (let d = -weit; d <= weit; d++) if (t + d >= Math.max(tief, Math.min(t, i === 0 && fuss && klasse(t + d) === N[0] ? FUSS_AB : GRIFF_AB)) && t + d <= hoch && klang.includes(klasse(t + d))) l.push(t + d);
      return l.sort((a, b) => Math.abs(a - t) - Math.abs(b - t)); // das Nahe zuerst: Ein guter Griff schneidet den Rest der Suche ab
    });
    let best = null, wert = Infinity; const v = [];
    /** Was mindestens noch dazukommt: Für jeden fehlenden Ton, der keinen Platz mehr findet, sein Preis, die billigsten zuerst. */
    const mindestens = (i) => { const f = N.flatMap((k, j) => (v.some((t) => klasse(t) === k) ? [] : [fehlt[j]])).sort((a, b) => a - b); return summe(f.slice(0, Math.max(0, f.length - (n - i)))); };
    const suche = (i, kosten) => {
      if (kosten >= wert || kosten + mindestens(i) >= wert) return;
      if (i === n) {
        const zahl = N.map((k) => v.filter((t) => klasse(t) === k).length);
        const ganz = kosten + summe(zahl.map((z, j) => (z ? 0 : fehlt[j]))) + 3 * Math.max(0, zahl[1] - 1) + 2 * Math.max(0, zahl[2] - 2);
        if (ganz < wert) { wert = ganz; best = [...v]; }
        return;
      }
      for (const t of wahl[i]) {
        if (i && t <= v[i - 1]) continue;
        // Eine tiefe Terz klingt matschig, eine tiefe Quinte nur leer. Die Oberstimme hört man am meisten.
        const stufe = N.indexOf(klasse(t)), schief = i === 0 && fuss && stufe > 0 ? (stufe === 1 && t < TIEF ? 7 : 5) : 0;
        const weg = Math.abs(t - toene[i]) * (i === n - 1 && n > 2 ? 1.5 : 1) + (vorher ? 0.5 * Math.abs(t - vorher[Math.min(i, vorher.length - 1)]) : 0);
        // Halbton und kleine None im selben Griff reiben hörbar: Die große Septime liegt über dem Grundton, oder er schweigt.
        const reibt = 5 * v.slice(0, i).filter((u) => t - u === 1 || t - u === 13).length;
        const matsch = i === 1 && v[0] < GRIFF_AB && t - v[0] < 7 ? 8 : 0;
        v[i] = t; suche(i + 1, kosten + schief + weg + reibt + matsch + (i < n - 1 && meide.includes(t) ? 6 : 0)); v.length = i;
      }
    };
    suche(0, 0);
    if (best) return best;
  }
  return oben === null ? toene.map((t) => herein(t, [tief, hoch])) : griffUmsetzen(toene, neu, tonart, { umfang: [tief, hoch], vorher, meide, fuss, bassDa, leer });
}

/**
 * Eine Linie (Melodie, Lauf oder die Oberstimme von Griffen). Derselbe Ton wird überall derselbe, und höher bleibt höher: So bleibt ein
 * Motiv ein Motiv und ein Lauf ein Lauf. `davor` ist `{ alt, neu }` des letzten Tons vor diesem Teil.
 */
export function linieUmsetzen(toene, alt, neu, tonart, { umfang: [tief, hoch] = [0, 127], schwer = () => true, davor = null } = {}) {
  const A = akkordKlassen(tonart, alt), N = akkordKlassen(tonart, neu), leiter = ortsleiter(tonart, neu);
  let bahn = null;
  for (const t of [...new Set(toene)].sort((x, y) => x - y)) {
    const orte = toene.flatMap((x, i) => (x === t ? [i] : [])), betont = orte.filter(schwer).length / orte.length, war = A.includes(klasse(t)), wahl = [];
    const anfang = davor && t === toene[0] ? Math.sign(t - davor.alt) : null;
    for (let d = -5; d <= 5; d++) {
      const x = t + d, k = klasse(x), im = N.includes(k);
      if (x < tief || x > hoch || !(im || !d || leiter.includes(k))) continue;
      // Neben dem Akkord ist nicht gleich falsch: Es reibt nur einen Halbton über einem Akkordton oder außerhalb der Leiter.
      const fremd = im ? 0 : war ? 4.5 + 3.5 * betont : betont * (N.includes(umlauf(k - 1)) || !leiter.includes(k) ? 3 : 0.9);
      wahl.push({ x, eigen: Math.abs(d) + fremd + (anfang === null || Math.sign(x - davor.neu) === anfang ? 0 : 1.5) });
    }
    if (!wahl.length) wahl.push({ x: herein(t, [tief, hoch]), eigen: 0 });
    bahn = wahl.map(({ x, eigen }) => {
      if (!bahn) return { t, x, kosten: eigen, von: null };
      let von = null, kosten = Infinity;
      for (const b of bahn) {
        const k = b.kosten + (x > b.x ? 0.4 * Math.abs(x - b.x - t + b.t) : x === b.x ? 4 : 12);
        if (k < kosten - 1e-9) { kosten = k; von = b; }
      }
      return { t, x, kosten: kosten + eigen, von };
    });
  }
  const wird = new Map();
  for (let am = bahn?.reduce((m, b) => (b.kosten < m.kosten - 1e-9 ? b : m)); am; am = am.von) wird.set(am.t, am.x);
  return toene.map((t) => wird.get(t));
}

// ── Tauschen ──────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Die Abschnitte, in die eine Note an den Grenzen der getauschten Teile zerfällt: `[{ von, bis, teil }]`, `teil` −1 außerhalb. */
function abschnitte(n, teile) {
  const a = start(n), e = ende(n), grenzen = [...new Set(teile.flatMap((t) => [t.von, t.bis]))].filter((g) => g > a && g < e).sort((x, y) => x - y);
  const vorgriff = grenzen.find((g) => g - a <= VORGRIFF || (g - a <= RAND && g - a < e - g));
  // Wiederholt sich eine Note in sich, bleibt sie ganz: Zwei Hälften schlügen doppelt so dicht. Eine gesungene Silbe auch: Sie sängen das Wort zweimal.
  const schnitte = (n.ratchet ?? 1) > 1 || n.silbe > 0 ? [] : grenzen.filter((g) => g - a > RAND && e - g > RAND);
  return [a, ...schnitte].map((von, i, l) => {
    const ort = i ? von : vorgriff ?? a;
    return { von, bis: l[i + 1] ?? e, teil: teile.findIndex((t) => ort >= t.von && ort < t.bis) };
  });
}

/** Rechnet die getauschten Teile auf eine Stimme: Notenkennung → Abschnitte mit ihren Tönen. `haelt`: Sie bleibt, wo der Bass hält. */
function stimmeUmsetzen(stimme, teile, bassDa, haelt) {
  const je = new Map(), jeTeil = teile.map(() => []);
  for (const n of stimme.noten) {
    const l = abschnitte(n, teile).map((x) => ({ ...x, note: n, ton: n.pitch }));
    if (l.every((x) => x.teil < 0)) continue;
    je.set(n.id, l);
    for (const x of l) if (x.teil >= 0) jeTeil[x.teil].push(x);
  }
  if (!je.size) return je;
  /** Der Griff und der Ton unmittelbar vor einem Teil, damit die Stimmen von dort aus weitergehen. */
  const davor = (von) => {
    const n = stimme.noten.filter((x) => start(x) < von - VORGRIFF).at(-1);
    if (!n) return null;
    const x = je.get(n.id)?.filter((y) => y.von < von).at(-1);
    return { alt: n.pitch, neu: x?.ton ?? n.pitch, seit: von - ende(n) };
  };
  teile.forEach((teil, nr) => {
    const da = jeTeil[nr], { tonart, alt, neu } = teil, { umfang, bass } = stimme, unten = [Math.max(umfang[0], Math.min(BASS_AB, stimme.tief)), umfang[1]];
    if (!da.length || (teil.haelt && haelt)) return;
    const gruppen = griffe(da.sort((a, b) => a.von - b.von), (x) => x.von, (x) => x.note.pitch).map((g) => {
      const toene = [...new Set(g.map((x) => x.note.pitch))];
      return { g, toene, griff: istGriff(toene), von: g[0].von, bis: Math.max(...g.map((x) => x.bis)) };
    });
    // Zuerst die Linie: bei einem Bass seine Einzeltöne, sonst die Oberstimme von allem.
    const linie = bass ? gruppen.filter((x) => !x.griff) : gruppen, fuehrt = linie.map((x) => (bass ? x.toene[0] : x.toene.at(-1)));
    const v = davor(teil.von);
    const wird = bass ? bassUmsetzen(fuehrt, alt, neu, tonart, unten) : linieUmsetzen(fuehrt, alt, neu, tonart, { umfang, davor: v && v.seit < TAKT / 2 ? v : null,
      schwer: (i) => Math.abs(linie[i].von - Math.round(linie[i].von / VIERTEL) * VIERTEL) <= GRIFF_TICKS || linie[i].bis - linie[i].von >= LANG });
    linie.forEach((x, i) => { x.neu = wird[i]; if (!x.griff) for (const y of x.g) y.ton = herein(y.note.pitch + wird[i] - fuehrt[i], umfang); });
    // Dann die Griffe darunter. Gibt es nur einen obersten Ton, darf er sich nach dem Griff richten.
    const bewegt = new Set(fuehrt).size > 1, [grund, , quinte] = akkordKlassen(tonart, alt), voll = gruppen.filter((x) => x.griff), getragen = bassDa(teil), gemerkt = new Map(); let vorher = null;
    for (const x of voll) {
      const wort = x.toene.join();
      if (!gemerkt.has(wort)) {
        const gleiche = voll.filter((y) => y.toene.join() === wort), meide = linie.filter((y) => !y.griff && gleiche.some((z) => y.von < z.bis && y.bis > z.von)).map((y) => y.neu);
        const leer = x.toene.every((t) => klasse(t) === grund || klasse(t) === quinte);
        // Ein Kraftakkord bleibt einer und rückt als Ganzes.
        gemerkt.set(wort, leer && x.toene[0] < TIEF ? bassUmsetzen(x.toene, alt, neu, tonart, unten) : griffUmsetzen(x.toene, neu, tonart, { umfang, vorher, meide, leer, bassDa: getragen, oben: bewegt && !bass && !leer ? x.neu : null,
          fuss: x.toene[0] < TIEF + 6 && (klasse(x.toene[0]) === grund || !getragen) }));
      }
      vorher = gemerkt.get(wort);
      for (const y of x.g) y.ton = vorher[x.toene.indexOf(y.note.pitch)];
    }
  });
  return je;
}

const zeit = (tick) => ({ tick, subTick: 0 });
/**
 * Aus Abschnitten wieder Noten: Was denselben Ton behält, bleibt eine Note. Die erste trägt die Kennung weiter, spätere bekommen eine eigene.
 * Ein langer Ton greift 60 Ticks in seinen Nachfolger, damit ein Chor binden kann.
 */
function kinderVon(note, stuecke, alteKinder, kennung, bindet) {
  const zusammen = [];
  for (const x of stuecke) { const l = zusammen.at(-1); if (l && l.ton === x.ton) l.bis = x.bis; else zusammen.push({ von: x.von, bis: x.bis, ton: x.ton }); }
  if (zusammen.length === 1) return [zusammen[0].ton === note.pitch ? note : { ...note, pitch: zusammen[0].ton }];
  return zusammen.map((x, i) => {
    const bis = i + 1 < zusammen.length && bindet ? x.bis + 60 : x.bis, laenge = zeit(bis - x.von);
    if (!i) return { ...note, pitch: x.ton, duration: laenge };
    const schon = alteKinder.find((k, j) => j && start(k) === x.von);
    return { ...note, id: schon?.id ?? kennung(), pitch: x.ton, start: zeit(x.von), duration: laenge, originalStart: null };
  });
}

/** Eine Note als Text, gleich in welcher Reihenfolge ihre Felder stehen. Noten werden nie verändert, nur ersetzt. */
const texte = new WeakMap();
function text(n) {
  if (!n) return '';
  if (!texte.has(n)) texte.set(n, JSON.stringify(Object.entries(n).sort(([a], [b]) => (a < b ? -1 : 1))));
  return texte.get(n);
}
const LEER = Object.freeze({ teile: Object.freeze([]), herkunft: new Map() });
/** Gehört ein Abschnitt dieser Note in den Teil? */
const beruehrt = (n, t) => start(n) < t.bis && ende(n) > t.von && abschnitte(n, [t]).some((x) => x.teil === 0);
/** Woran man erkennt, dass in einem Teil noch dasselbe steht: eine Zahl über alle Noten, die ihn berühren. */
function zeichen(noten, t) {
  let h = 0x811C9DC5;
  for (const w of noten.filter((n) => beruehrt(n, t)).map(text).sort()) for (let i = 0; i < w.length; i++) h = Math.imul(h ^ w.charCodeAt(i), 0x01000193);
  return h >>> 0;
}

/**
 * Das Gedächtnis der Tausche. Ein Stand ist `{ teile: [{ von, bis, alt, neu, haelt, tonart, zeichen }], herkunft: Map(Kennung → { note, kinder
 * }) }`. Die letzten Stände bleiben liegen, darum stimmt es auch nach „Zurück“ und nach einem Musterwechsel.
 */
export function erstelleGedaechtnis(hoechstens = 40) {
  const jeMuster = new Map();
  /** Der Stand, der zu diesen Noten passt; ein Teil, in dem etwas anderes steht, fällt heraus. */
  function stand(muster, noten) {
    const alle = jeMuster.get(muster) ?? [];
    if (!alle.length) return LEER;
    const da = new Map(noten.map((n) => [n.id, n])), passt = (h) => h.kinder.every((k) => da.get(k.id) === k || text(da.get(k.id)) === text(k)), schon = new Map();
    const jetzt = (t) => { const wo = `${t.von}-${t.bis}`; if (!schon.has(wo)) schon.set(wo, zeichen(noten, t)); return schon.get(wo); };
    let best = LEER;
    for (let i = alle.length - 1; i >= 0; i--) {
      const s = alle[i];
      let teile = s.teile.filter((t) => jetzt(t) === t.zeichen), rest = new Map([...s.herkunft].filter(([, h]) => passt(h)));
      if (teile.length === s.teile.length && rest.size === s.herkunft.size) return s;
      // Ein Teil gilt nur, wenn alles darin noch so steht, und eine Note nur, wenn alle ihre Teile gelten. Eine fällt mit dem anderen.
      for (let vorher = -1; vorher !== teile.length + rest.size;) {
        vorher = teile.length + rest.size;
        const kaputt = [...s.herkunft].filter(([id]) => !rest.has(id)).map(([, h]) => h.note);
        teile = teile.filter((t) => !kaputt.some((n) => beruehrt(n, t)));
        rest = new Map([...rest].filter(([, h]) => s.teile.every((t) => teile.includes(t) || !beruehrt(h.note, t))));
      }
      if (teile.length > best.teile.length) best = { teile, herkunft: rest };
    }
    return best;
  }
  return { stand, merke(muster, s) { const l = jeMuster.get(muster) ?? []; jeMuster.set(muster, [...l.slice(1 - hoechstens), s]); } };
}

/** Der gewählte Akkord zwischen `von` und `bis`, falls dieser Stand ihn kennt; aus einer anderen Tonart als Töne. */
export function gewaehlterAkkord(stand, von, bis, tonart) {
  const t = stand.teile.find((x) => x.von <= von && x.bis >= bis);
  if (!t) return null;
  return t.tonart.grundton === tonart.grundton && t.tonart.leiter === tonart.leiter ? t.neu : { toene: akkordToene(t.tonart, t.neu), lose: true };
}

function ursprung(noten, s) {
  if (!s.herkunft.size) return noten;
  const kinder = new Set([...s.herkunft.values()].flatMap((h) => h.kinder.map((k) => k.id)));
  return [...noten.filter((n) => !kinder.has(n.id)), ...[...s.herkunft.values()].map((h) => h.note)];
}

/**
 * Tauscht den Akkord in jedem der `bereiche` (`[von, bis]`), Takt für Takt, in allen Tonspuren: `{ weg, setzen, spuren, stand }` für den Schreibweg und das
 * Gedächtnis. `spuren` sind die Kennungen der Spuren, in denen sich etwas ändert. Gerechnet wird immer aus dem Ursprung, nie aus dem letzten
 * Tausch: Wer fünf Akkorde ausprobiert, verliert dabei nichts.
 */
export function akkordTauschen({ noten, spuren, umfangVon, bereiche, neu, tonart, haelt = false, stand = LEER, kennung }) {
  const basis = ursprung(noten, stand), stimmen = tonstimmen(spuren, basis, umfangVon), lies = (a, b) => akkordLesen(stimmen, a, b, tonart);
  let teile = [...stand.teile];
  for (const [von, bis] of bereiche) {
    teile = teile.flatMap((t) => (t.bis <= von || t.von >= bis ? [t] : [...(t.von < von ? [{ ...t, bis: von }] : []), ...(t.bis > bis ? [{ ...t, von: bis }] : [])]));
    for (let a = von; a < bis; a += TAKT) {
      const e = Math.min(bis, a + TAKT), mitte = a + TAKT / 2, halb = e - a === TAKT ? [lies(a, mitte), lies(mitte, e)] : [];
      if (gleicherAkkord(tonart, lies(a, e), neu)) continue;
      // Wechselt der Grundton mitten im Takt, geht jede Hälfte von ihrem eigenen Akkord aus.
      const geteilt = halb.length && halb.every((x) => x?.sicher) && akkordKlassen(tonart, halb[0])[0] !== akkordKlassen(tonart, halb[1])[0];
      for (const [v, b] of geteilt ? [[a, mitte], [mitte, e]] : [[a, e]]) {
        const alt = lies(v, b) ?? aufGrundton(stimmen, v, b, tonart);
        if (alt && !gleicherAkkord(tonart, alt, neu)) teile.push({ von: v, bis: b, alt, neu, haelt, tonart });
      }
    }
  }
  teile.sort((a, b) => a.von - b.von);
  const herkunft = new Map(), da = new Map(noten.map((n) => [n.id, n])), setzen = [], anders = new Set();
  // Ein Bass, der liegen bleibt, trägt den neuen Grundton nicht.
  const baesse = stimmen.filter((s) => s.bass), bassDa = (t) => baesse.some((s) => !(t.haelt && bleibtLiegen(stimmen, s)) && s.noten.some((n) => anteil(n, t.von, t.bis) > 0));
  for (const s of stimmen) for (const [id, stuecke] of stimmeUmsetzen(s, teile, bassDa, bleibtLiegen(stimmen, s))) {
    const note = stuecke[0].note, kinder = kinderVon(note, stuecke, stand.herkunft.get(id)?.kinder ?? [], kennung, !s.bass);
    if (kinder.length > 1 || kinder[0] !== note) herkunft.set(id, { note, kinder });
  }
  const geschrieben = new Set();
  const nimm = (n, spur) => { geschrieben.add(n.id); if (text(da.get(n.id)) !== text(n)) { setzen.push(n); anders.add(spur); } };
  for (const { note, kinder } of herkunft.values()) for (const k of kinder) nimm(k, note.trackId);
  for (const [id, { note }] of stand.herkunft) if (!herkunft.has(id)) nimm(note, note.trackId);
  const weg = [...stand.herkunft.values()].flatMap((h) => h.kinder).filter((k) => !geschrieben.has(k.id));
  for (const k of weg) anders.add(k.trackId);
  const fort = new Set(weg.map((k) => k.id)), ersatz = new Map(setzen.map((n) => [n.id, n]));
  const danach = [...noten.filter((n) => !fort.has(n.id) && !ersatz.has(n.id)), ...setzen];
  return { weg: [...fort], setzen, spuren: [...anders], stand: { teile: teile.map((t) => ({ ...t, zeichen: zeichen(danach, t) })), herkunft } };
}
