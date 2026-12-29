// Die Bilder der Klangbänke und des Chors: was echte Aufnahmen an Reglern haben und ein Oszillator nicht.
//
//   klangfilter das Spektrum der gewählten Spielart, aus den Aufnahmen gemessen, und darüber das Filter: Stärke macht es lauter
//   und heller, Wärme hebt die Tiefen, der Körper schiebt die Farbe, ohne den Ton zu ändern; gestrichelt der Anschlag
//   mit Biss, fein gepunktet, was das Filter wegnimmt; dahinter live, was wirklich klingt
import { bildAnmelden, bildVon, bildWerkzeug as W } from './geraet-modulbild.js';
import { VOKALE } from './chor-bilder.js';
import { filterBei, hzZuX, klemme, xZuHz } from './geraet-klangbild.js';
import { streuwert } from './streuung.js';

const { OBEN, UNTEN, satt, zug, haar, schrift, punkt, jetztPunkt, beruehrt, rgba, ort, dbY } = W;
const glatt = (x) => { const u = klemme(x, 0, 1); return u * u * (3 - 2 * u); };

// ── Klangfarbe ──────────────────────────────────────────────────────────────────────────────────────────────────
/**
 * Das Spektrum an `hz` in dB: die gemessene Farbe, um den Körper verschoben, dazu Wärme und Lautstärke.
 * Eine höhere Aufnahme tiefer gespielt klingt größer: Ein großer Körper schiebt die Farbe nach unten (`lage`).
 */
export function klangfarbeBei(farbe, hz, { kraft, waerme, koerper, biss = 0, luft = 0 }) {
  const k = klemme(kraft + 0.45 * biss, 0, 1);
  // „Luft“ (`hauche`) legt über 5 kHz eigene Obertöne dazu: bei 1 zwölf Dezibel, bei der Hälfte sieben.
  const hauch = Math.sqrt(1 + 14.8 * luft * luft * glatt(Math.log2(hz / 3500)));
  const regal = (1 + 0.9 * waerme / (1 + (hz / 280) ** 2)) * (1 - 0.17 * waerme) * hauch;
  // `forme`: 9 dB zwischen leise und laut, der Biss gibt am Anschlag bis zur Hälfte dazu.
  return farbe(hz * 2 ** (koerper / 12), k) + 20 * Math.log10(regal * (1 + 0.5 * biss)) + 9 * (k - 1);
}
const FILTER = bildVon('filter');
/** Die Klangfarbe, wie sie an `hz` in das Filter geht, und der Ton, dessen Obertöne das Bild zeigt. */
function farbeJetzt(z) {
  const { r, wert } = z, { ton, db } = r.farbe(wert), w = { kraft: wert(r.staerke), waerme: wert(r.waerme), koerper: wert(r.koerper), luft: r.luft ? wert(r.luft) : 0 };
  return { grund: 440 * 2 ** ((ton - 69) / 12), roh: (hz, biss = 0) => klangfarbeBei(db, hz, { ...w, biss }), siebt: (hz) => filterBei(z.modell, wert, hz, wert('filter.baseHz')) };
}
/** Der Gipfel der Klangfarbe: Dort fasst man sie an. */
function gipfel(z) {
  const { roh, siebt } = farbeJetzt(z);
  let best = { x: 0.5, db: -Infinity };
  for (let i = 0; i <= 96; i += 1) { const x = i / 96, db = roh(xZuHz(x)) + siebt(xZuHz(x)); if (db > best.db) best = { x, db }; }
  return { x: klemme(best.x * z.b, 6, z.b - 6), y: ort(z).y(dbY(best.db)) };
}
const tiefPunkt = (z) => { const hz = z.wert('filter.lowCutHz'); return { x: klemme(hzZuX(hz) * z.b, 6, z.b - 6), y: ort(z).y(dbY(filterBei(z.modell, z.wert, hz, z.wert('filter.baseHz')))) }; };
const klangfilter = {
  raster: FILTER.raster, mess: FILTER.mess, jetzt: FILTER.jetzt, rad: FILTER.rad,
  kurve(g, z) {
    const { r, wert } = z, { grund, roh, siebt } = farbeJetzt(z), biss = wert(r.biss), n = Math.max(80, Math.min(260, Math.round(z.b / 2)));
    const linie = (db) => Array.from({ length: n + 1 }, (_, i) => ({ x: i / n, y: dbY(db(xZuHz(i / n))) }));
    const an = beruehrt(z, r.staerke, r.waerme, r.koerper, r.luft), beisst = beruehrt(z, r.biss), nach = (hz) => roh(hz) + siebt(hz);
    if (!z.geist) {
      // Fein gepunktet, was die Aufnahme ohne Filter hätte.
      zug(g, z, linie(roh), { a: 0.38, dick: 1, strich: [1, 3], farbe: z.f.licht });
      if (biss > 0.01) zug(g, z, linie((hz) => roh(hz, biss) + siebt(hz)), { a: beisst ? 1 : 0.45, dick: beisst ? 1.5 : 1, strich: [4, 3], farbe: beisst ? z.f.hell : z.f.licht });
      // Die Obertöne eines Tons bleiben stehen, wenn der Körper die Farbe darüber schiebt. Je dichter, desto blasser:
      // Am Ende gehen sie in der Fläche auf.
      const o = ort(z), unten = o.y(0);
      let davor = -40;
      for (let k = 1; k * grund < 18000; k += 1) {
        const x = hzZuX(k * grund) * z.b, weit = x - davor;
        if (weit < 1.5) break;
        davor = x;
        haar(g, x, o.y(dbY(nach(k * grund))), x, unten, rgba(an ? z.f.hell : z.f.licht, 0.5 * Math.min(1, weit / 9)));
      }
    }
    zug(g, z, linie(nach), { flaeche: 0.13, a: an ? 1 : 0.6, farbe: an ? z.f.hell : z.f.licht, dick: an ? 1.75 : 1 });
    FILTER.kurve(g, z);
    if (z.geist) return;
    for (const [kennung, p] of [['tief', tiefPunkt(z)], ['gipfel', gipfel(z)]]) punkt(g, z, p.x, p.y, z.greift === kennung);
  },
  griffe: (z) => [
    ...FILTER.griffe(z),
    { kennung: 'tief', ids: ['filter.lowCutHz'], punkt: tiefPunkt(z), rechne: (s, dx) => [['filter.lowCutHz', xZuHz(hzZuX(s.w[0]) + dx / z.b)]] },
    // Der Berg folgt der Hand: ein Halbton Körper ist genau ein Halbton auf der Achse.
    { kennung: 'gipfel', ids: [z.r.koerper, z.r.staerke], punkt: gipfel(z),
      rechne: (s, dx, dy) => [[z.r.koerper, s.w[0] - 12 * Math.log2(xZuHz(0.5 + dx / z.b) / xZuHz(0.5))], [z.r.staerke, s.w[1] - dy / 90]] },
  ],
};

// ── Spieler ─────────────────────────────────────────────────────────────────────────────────────────────────────
/** Die Spieler eines Tons (`richte_ein`): Gewicht und Platz im Bild; der zweite kommt bis zur halben Drehung dazu. */
export function spielerListe(anteil) {
  return [{ gewicht: 1, platz: 0 }, { gewicht: 0.63 * glatt(2 * anteil), platz: 0.42 }, { gewicht: 0.5 * glatt(2 * anteil - 1), platz: -0.5 }];
}
/** So weit reicht der Fächer; daneben stehen „L“ und „R“ (fünf Punkte Abstand, ein Buchstabe) noch auf dem Glas. */
const strahl = (z) => Math.min(z.h - OBEN - UNTEN - 3, z.b / 2 - 13);
/** Der halbe Öffnungswinkel des Bilds bei `breite` (0 bis 1,5), im Bogenmaß. */
const offen = (breite) => klemme(breite / 1.5, 0, 1) * 0.47 * Math.PI;
/** Wo jeder Spieler sitzt: `w` sein Winkel, `x` und `y` seine Stelle im Bild. */
function sitze(z) {
  const o = ort(z), mitte = 0.68 * strahl(z), weit = offen(z.wert(z.r.breite));
  return spielerListe(z.wert(z.r.spieler)).filter((s) => s.gewicht >= 0.02).map((s) => {
    const w = -Math.PI / 2 + s.platz / 0.5 * 0.72 * weit;
    return { ...s, w, x: o.x(0.5) + Math.cos(w) * mitte, y: o.y(0.03) + Math.sin(w) * mitte, dick: 3 + 4.5 * s.gewicht };
  });
}
/** Der Bogen, auf dem ein Spieler schwebt: beiderseits seines Platzes um die Mitte der Bühne. */
function schwebebogen(g, z, s, menge, farbe, a) {
  if (!(menge > 0.01)) return;
  const o = ort(z), r = 0.68 * strahl(z), weit = (s.dick + 3 + 18 * menge) / r;
  g.beginPath();
  g.arc(o.x(0.5), o.y(0.03), r, s.w - weit, s.w + weit);
  g.strokeStyle = rgba(farbe, a);
  g.lineWidth = 3;
  g.lineCap = 'round';
  g.stroke();
}
const ensemble = {
  raster(g, z) {
    const o = ort(z), r = strahl(z), x = o.x(0.5), y = o.y(0.03);
    g.strokeStyle = z.f.gitter;
    g.lineWidth = 1;
    for (const k of [1, 0.68, 0.36]) { g.beginPath(); g.arc(x, y, r * k, Math.PI, 2 * Math.PI); g.stroke(); g.strokeStyle = z.f.fein; }
    haar(g, x, y - r, x, y, z.f.fein);
    schrift(g, z, 'L', x - r - 5, y, 'right');
    schrift(g, z, 'R', x + r + 5, y);
  },
  kurve(g, z) {
    const { r, wert } = z, o = ort(z), lang = strahl(z), x = o.x(0.5), y = o.y(0.03), weit = offen(wert(r.breite)), bewegt = wert(r.bewegung);
    const breit = beruehrt(z, r.breite), viele = beruehrt(z, r.spieler), schwebt = beruehrt(z, r.bewegung);
    // Der Fächer: so weit reicht das Stereobild.
    g.beginPath();
    g.moveTo(x, y);
    g.arc(x, y, lang, -Math.PI / 2 - weit, -Math.PI / 2 + weit);
    g.closePath();
    if (!z.geist) { g.fillStyle = rgba(z.f.licht, satt(0.1)); g.fill(); }
    g.strokeStyle = rgba(breit ? z.f.hell : z.f.licht, z.geist ? 0.34 : breit ? 1 : 0.6);
    g.lineWidth = breit ? 1.5 : 1;
    g.setLineDash(z.geist ? [2, 3] : []);
    g.stroke();
    g.setLineDash([]);
    if (z.geist) return;
    // Das Schweben: Jeder Spieler wandert frei um seine Stimmung, höchstens sieben Cent (`d_bei`). Der Bogen zeigt, wie weit.
    for (const s of sitze(z)) schwebebogen(g, z, s, bewegt, schwebt ? z.f.hell : z.f.licht, schwebt ? 1 : 0.45);
    for (const s of sitze(z)) {
      g.beginPath();
      g.arc(s.x, s.y, s.dick, 0, 2 * Math.PI);
      g.fillStyle = rgba(z.f.grund, 1);
      g.fill();
      g.fillStyle = rgba(viele ? z.f.hell : z.f.licht, 0.3 + 0.5 * s.gewicht);
      g.fill();
      g.strokeStyle = rgba(viele ? z.f.hell : z.f.licht, 1);
      g.lineWidth = 1.5;
      g.stroke();
    }
  },
  /** Jetzt: wer gerade spielt, so hell, wie sein Ton steht, und wo der gemessene Klang im Bild steht, als Marke auf dem Bogen. */
  jetzt(g, z) {
    const { links, rechts, lebt, innen } = z.live, spielen = innen?.eigen?.[2], steht = klemme(innen?.huelle ?? 0, 0, 1);
    if (lebt && spielen > 0 && steht > 0.01) {
      for (const s of sitze(z).slice(0, Math.round(spielen))) {
        schwebebogen(g, z, s, z.wert(z.r.bewegung), z.f.jetzt, 0.5 * steht);
        g.beginPath();
        g.arc(s.x, s.y, s.dick, 0, 2 * Math.PI);
        g.fillStyle = rgba(z.f.grund, 1);
        g.fill();
        g.beginPath();
        g.arc(s.x, s.y, s.dick * (0.35 + 0.3 * steht), 0, 2 * Math.PI);
        g.fillStyle = rgba(z.f.jetzt, 0.3 + 0.7 * steht);
        g.fill();
      }
    }
    if (!lebt || !(links + rechts > 1e-4)) return;
    const o = ort(z), w = -Math.PI / 2 + klemme((rechts - links) / (rechts + links) * 1.6, -1, 1) * 0.47 * Math.PI, r = strahl(z), x = o.x(0.5), y = o.y(0.03);
    g.strokeStyle = rgba(z.f.jetzt, 1);
    g.lineWidth = 2;
    g.lineCap = 'round';
    g.beginPath(); g.moveTo(x + Math.cos(w) * (r - 6), y + Math.sin(w) * (r - 6)); g.lineTo(x + Math.cos(w) * r, y + Math.sin(w) * r); g.stroke();
  },
  griffe: (z) => [{
    kennung: 'ensemble', ids: [z.r.breite, z.r.spieler], flaeche: true, punkt: { x: 0.5 * z.b, y: null },
    rechne: (s, dx, dy) => [[z.r.breite, s.w[0] + 1.5 * dx / (0.45 * z.b) * (s.x >= z.b / 2 ? 1 : -1)], [z.r.spieler, s.w[1] - dy / 90]],
  }],
  rad: (z) => z.r.bewegung,
};

// ── Vokalweg ────────────────────────────────────────────────────────────────────────────────────────────────────
/** Links stehen die Vokale; daneben beginnt die Zeit. */
const VOKAL_AB = 20;
const vokalY = (v) => 0.07 + 0.86 * klemme(v, 0, 1);
/** Der Vokal an `t` Sekunden (`weg_ziel`): ohne Fahrzeit steht er, sonst fährt er weich zum Ziel. */
export function vokalBei(t, { von, ziel, dauer, ab = 0 }) {
  return klemme(von + ab + (dauer > 0 ? (ziel - von) * glatt(t / dauer) : 0), 0, 1);
}
const zeitX = (z, anteil) => (VOKAL_AB + (z.b - VOKAL_AB - 8) * (0.04 + 0.92 * anteil)) / z.b;
/** Wie weit eine Note der Stärke `v` (0..1) neben dem eingestellten Vokal beginnt (`starte_mit`): eine mittlere auf ihm. */
export const vokalAb = (faerbt, v) => faerbt * (v - 0.787) * (v < 0.787 ? 1.27 : 4.69);
/** Wie stark die Note angeschlagen ist, die seit `t` Sekunden klingt; ohne Lauf kennt das Bild sie nicht. */
function anschlagSeit(z, t) {
  const { tick, bpm } = z.live;
  if (!Number.isFinite(tick) || !z.spiel?.noten.length) return null;
  const an = tick - t * bpm * 16;
  return z.spiel.noten.reduce((a, n) => (Math.abs(n.an - an) < Math.abs(a.an - an) ? n : a)).kraft / 127;
}
/** So lange dauert ein Konsonant höchstens (`SILBE_S`; „M“ ist nach `SUMMEN_S` und `LIPPEN_S` offen). */
const SILBE_S = 0.16;
const SUMMEN_S = 0.11, LIPPEN_S = 0.07;
/** „M“: wie lange der Mund zu bleibt und wie lange er sich öffnet (`mundzeiten`). Kurz gespielt (Einsatz „Stich“) beides höchstens
 *  ein Zweiunddreißigstel. */
export const mundzeiten = (einsatz, bpm) => [SUMMEN_S, LIPPEN_S].map((s) => (Math.round(einsatz) === 2 ? Math.min(s, 7.5 / bpm) : s));
/** Wie laut das Rauschen der Silbe `t` Sekunden nach dem Einsatz ist (`silbenhuelle`): 1 ist „H“, 2 ist „T“. Bei „M“ (3) ist es,
 *  wie weit der Mund noch zu ist (`summe`). */
export function silbenhuelle(art, t, [zu, auf] = [SUMMEN_S, LIPPEN_S]) {
  if (!(art > 0) || !(t >= 0)) return 0;
  if (art === 3) return 1 - glatt((t - zu) / auf);
  const ende = klemme((SILBE_S - t) * 50, 0, 1);
  if (art === 2) return ende * (Math.min(1, t / 0.0008) * Math.exp(-t / 0.007) + 0.22 * Math.min(1, t / 0.004) * Math.exp(-t / 0.022));
  return ende * Math.min(1, t / 0.018) ** 2 * Math.exp(-Math.max(0, t - 0.018) / 0.022);
}
/** Der Konsonant sitzt auf dem Vokal, den er eröffnet, auf derselben Zeitachse: je Punkt ein Korn, so hoch wie sein Pegel. „M“ ist
 *  kein Rauschen, sondern der Ton bei geschlossenem Mund: eine volle Fläche, die sich auf den Vokal zuspitzt. */
function maleSilbe(g, z) {
  const { r, wert } = z, art = Math.round(wert(r.silbe)), hoch = 0.7 * wert(r.silbenpegel);
  if (!(art > 0) || !(hoch > 0)) return;
  const o = ort(z), an = beruehrt(z, r.silbe, r.silbenpegel), mitte = vokalY(wert(r.von)), von = Math.round(zeitX(z, 0) * z.b), weit = 0.92 * (z.b - VOKAL_AB - 8);
  const mund = mundzeiten(wert('sample.startMode') || 0, z.live?.bpm || 130);
  g.fillStyle = rgba(an ? z.f.hell : z.f.licht, z.geist ? 0.3 : an ? 1 : 0.85);
  for (let i = 0; i <= weit * Math.sqrt((art === 3 ? mund[0] + mund[1] : SILBE_S) / 16); i += 1) {
    const halb = hoch * Math.min(1, silbenhuelle(art, 16 * ((i + 0.5) / weit) ** 2, mund)) * (art === 3 ? 0.7 : 0.4 + 0.6 * streuwert(i));
    const oben = o.y(klemme(mitte + halb, 0, 1)), unten = o.y(klemme(mitte - halb, 0, 1));
    if (unten - oben > 0.5) g.fillRect(von + i, oben, 1, unten - oben);
  }
}
const vokalweg = {
  lauf: true,
  raster(g, z) {
    for (const v of VOKALE) {
      const y = ort(z).y(vokalY(v.wert));
      haar(g, VOKAL_AB, y, z.b, y, z.f.fein);
      schrift(g, z, v.wort, 11, y + 3.5, 'center');
    }
    haar(g, VOKAL_AB, OBEN, VOKAL_AB, z.h - UNTEN, z.f.gitter);
    // Die Zeit steht wie am Knopf: das Ende des Reglers ist der rechte Rand.
    for (const s of [1, 4]) { const x = zeitX(z, Math.sqrt(s / 16)) * z.b; haar(g, x, OBEN, x, z.h - UNTEN, z.f.fein); if (z.b > 170) schrift(g, z, `${s} s`, x + 3, z.h - UNTEN - 2); }
  },
  kurve(g, z) {
    const { r, wert } = z, o = { von: wert(r.von), ziel: wert(r.ziel), dauer: wert(r.dauer) }, faerbt = wert(r.faerbt), max = 16, n = 90;
    const linie = (ab) => Array.from({ length: n + 1 }, (_, i) => ({ x: zeitX(z, i / n), y: vokalY(vokalBei(max * (i / n) ** 2, { ...o, ab })) }));
    // Leise und laute Noten beginnen bei einem anderen Vokal.
    if (faerbt > 0.01 && !z.geist) {
      const an = beruehrt(z, r.faerbt);
      for (const ab of [-faerbt, faerbt]) zug(g, z, linie(ab), { a: an ? 1 : 0.4, dick: 1, farbe: an ? z.f.hell : z.f.mess, strich: ab < 0 ? [2, 3] : null });
    }
    const an = beruehrt(z, r.von, r.ziel, r.dauer);
    zug(g, z, linie(0), { farbe: an ? z.f.hell : z.f.licht, dick: an ? 2.25 : 1.75, flaeche: 0.08 });
    maleSilbe(g, z);
    if (z.geist) return;
    const p = ort(z);
    for (const q of vokalPunkte(z)) punkt(g, z, q.x, p.y(q.y), z.greift === q.kennung);
  },
  jetzt(g, z) {
    const { lebt, innen } = z.live, t = innen?.seitS, { r, wert } = z;
    if (!lebt || !(t >= 0) || !(innen.huelle > 0.004)) return;
    const bei = Math.sqrt(klemme(t / 16, 0, 1)), x = zeitX(z, bei) * z.b, faerbt = wert(r.faerbt), v = faerbt > 0.01 ? anschlagSeit(z, t) : 0.787;
    haar(g, x, OBEN, x, z.h - UNTEN, rgba(z.f.jetzt, 0.4));
    // Färbt der Anschlag den Vokal, steht im Stand nur die Zeit da: Wie stark ein angesungener Ton ist, weiß das Bild nicht.
    if (v === null) return;
    // Der Weg dieser Note, von ihrem eigenen Vokal bis zu dem, den sie gerade singt.
    const o = { von: wert(r.von), ziel: wert(r.ziel), dauer: wert(r.dauer), ab: vokalAb(faerbt, v) }, n = Math.max(2, Math.ceil(90 * bei));
    zug(g, z, Array.from({ length: n + 1 }, (_, i) => ({ x: zeitX(z, bei * i / n), y: vokalY(vokalBei(16 * (bei * i / n) ** 2, o)) })), { farbe: z.f.hell, dick: 2.5 });
    jetztPunkt(g, z, x, ort(z).y(vokalY(vokalBei(t, o))));
  },
  griffe(z) {
    const { r } = z, p = ort(z), hoch = 0.86 * (z.h - OBEN - UNTEN), breit = 0.92 * (z.b - VOKAL_AB - 8);
    return vokalPunkte(z).map((q) => (q.kennung === 'von'
      ? { kennung: 'von', ids: [r.von], punkt: { x: q.x, y: p.y(q.y) }, rechne: (s, dx, dy) => [[r.von, s.w[0] - dy / hoch]] }
      : { kennung: 'ziel', ids: [r.dauer, r.ziel], punkt: { x: q.x, y: p.y(q.y) }, rechne: (s, dx, dy) => [[r.dauer, z.ausAnteil(r.dauer, s.a[0] + dx / breit)], [r.ziel, s.w[1] - dy / hoch]] }));
  },
};
function vokalPunkte(z) {
  const { r, wert } = z;
  return [{ kennung: 'von', x: zeitX(z, 0) * z.b, y: vokalY(wert(r.von)) }, { kennung: 'ziel', x: zeitX(z, z.anteil(r.dauer)) * z.b, y: vokalY(wert(r.dauer) > 0 ? wert(r.ziel) : wert(r.von)) }];
}

// ── Vokalspur ───────────────────────────────────────────────────────────────────────────────────────────────────
/** Vokalwechsel je Takt zu den Stufen der Vokalspur (`VOKALE_JE_TAKT` in `probenspiel.rs`); 0 heißt aus. */
export const VOKALE_JE_TAKT = Object.freeze([0, 16, 8, 4, 2, 1]);
const jeTakt = (z) => VOKALE_JE_TAKT[Math.round(z.wert(z.r.takt))] ?? 0;
const spurX = (z, anteil) => (VOKAL_AB + (z.b - VOKAL_AB) * anteil) / z.b;
/** Vier Vokale nacheinander, von U unten bis I oben wie im Bild daneben; dahinter die Schläge des Takts: Je langsamer die Spur, desto
 *  mehr Schläge hält ein Vokal. Ohne Spur steht der Vokal des Reglers als eine Linie da, und die vier warten gestrichelt. */
const vokalspur = {
  lauf: true,
  raster(g, z) {
    for (const v of VOKALE) {
      const y = ort(z).y(vokalY(v.wert));
      haar(g, VOKAL_AB, y, z.b, y, z.f.fein);
      schrift(g, z, v.wort, 11, y + 3.5, 'center');
    }
    const je = jeTakt(z), schlaege = je ? 16 / je : 4;
    for (let i = 0; i < schlaege; i += 1) { const x = spurX(z, i / schlaege) * z.b; haar(g, x, OBEN, x, z.h - UNTEN, i % 4 ? z.f.fein : z.f.gitter); }
  },
  kurve(g, z) {
    const { r, wert } = z, je = jeTakt(z), an = beruehrt(z, r.takt);
    // Der Weg vom einen zum anderen dauert 22 ms (`gleite`); gezeichnet so steil, wie er bei 130 BPM ist.
    const weg = je ? 0.022 * je / 1.85 : 0.02, stufen = [];
    r.vokale.forEach((id, i) => { const y = vokalY(wert(id)); stufen.push({ x: spurX(z, (i + (i ? weg / 2 : 0)) / 4), y }, { x: spurX(z, (i + 1 - (i < 3 ? weg / 2 : 0)) / 4), y }); });
    zug(g, z, stufen, je ? { farbe: an ? z.f.hell : z.f.licht, dick: an ? 2.25 : 1.75, flaeche: 0.12 } : { farbe: z.f.licht, a: 0.45, dick: 1, strich: [3, 3] });
    if (!je) { const y = vokalY(wert(r.von)); zug(g, z, [{ x: spurX(z, 0), y }, { x: 1, y }], { farbe: an ? z.f.hell : z.f.licht, dick: 1.75, flaeche: 0.08 }); }
    if (z.geist) return;
    r.vokale.forEach((id, i) => {
      const y = vokalY(wert(id));
      if (beruehrt(z, id)) zug(g, z, [{ x: spurX(z, i / 4), y }, { x: spurX(z, (i + 1) / 4), y }], { farbe: z.f.hell, dick: 2.5, flaeche: 0.3 });
      punkt(g, z, spurX(z, (i + 0.5) / 4) * z.b, ort(z).y(y), z.greift === `v${i}`);
    });
  },
  jetzt(g, z) {
    const { lebt, innen, tick } = z.live, je = jeTakt(z);
    // Über einen Takt hinaus zählt die Spur vom Anfang des Laufs; das Bild kennt nur die Stelle im Muster und zeigt dann nichts.
    if (!lebt || je < 4 || !Number.isFinite(tick) || !(innen?.huelle > 0.004)) return;
    const nr = tick / 3840 * je, i = Math.floor(nr) & 3, x = spurX(z, (i + nr - Math.floor(nr)) / 4) * z.b;
    haar(g, x, OBEN, x, z.h - UNTEN, rgba(z.f.jetzt, 0.4));
    jetztPunkt(g, z, x, ort(z).y(vokalY(z.wert(z.r.vokale[i]))));
  },
  griffe(z) {
    const hoch = 0.86 * (z.h - OBEN - UNTEN);
    return z.r.vokale.map((id, i) => ({ kennung: `v${i}`, ids: [id], punkt: { x: spurX(z, (i + 0.5) / 4) * z.b, y: ort(z).y(vokalY(z.wert(id))) }, rechne: (s, dx, dy) => [[id, s.w[0] - dy / hoch]] }));
  },
};

bildAnmelden('klangfilter', klangfilter);
bildAnmelden('ensemble', ensemble);
bildAnmelden('vokalweg', vokalweg);
bildAnmelden('vokalspur', vokalspur);

// ── Die Module, die alle Geräte mit Aufnahmen gemeinsam haben ───────────────────────────────────────────────────
export function anschlagLaut(wert, v) {
  const a = wert('sample.velocity'), d = wert('sample.dynamics');
  const f = (x) => (1 - 0.5 * a + 0.5 * a * (x / 0.787) ** 1.4) * 2 ** ((klemme(d + 1.5 * a * (x - 0.787), 0, 1) - 1) * 1.495);
  return f(v) / f(1);
}
/**
 * @param {{ farbe: (wert: Function) => { ton: number, db: (hz: number, kraft: number) => number }, los?: boolean }} o `farbe` nennt
 *   zu den Reglerwerten die gemessene Klangfarbe und den Ton (MIDI), dessen Obertöne das Bild zeigt; `los`: Die Bank hat eigene
 *   Aufnahmen für das Loslassen.
 */
export const bankGruppen = ({ farbe, los = false }) => ({
  spieler: { kennung: 'spieler', name: 'Spieler', symbol: 'spieler', bild: 'ensemble', regler: ['sample.players', 'sample.width', 'sample.motion'],
    r: { spieler: 'sample.players', breite: 'sample.width', bewegung: 'sample.motion' } },
  klang: { kennung: 'klang', name: 'Klang', symbol: 'spektrum', bild: 'klangfilter', breit: 1.2,
    regler: ['sample.dynamics', 'sample.bite', 'sample.warmth', 'sample.sizeSemitones', 'filter.baseHz', 'filter.resonance', 'filter.envOctaves', 'filter.lowCutHz'],
    r: { linie: true, farbe, staerke: 'sample.dynamics', biss: 'sample.bite', waerme: 'sample.warmth', koerper: 'sample.sizeSemitones' } },
  verlauf: { kennung: 'verlauf', name: 'Verlauf', symbol: 'huellkurve', bild: 'huelle', schalter: 'sample.startMode',
    regler: ['amp.attackSeconds', 'amp.decaySeconds', 'amp.sustain', 'amp.releaseSeconds', ...(los ? ['sample.releaseLayer'] : [])],
    r: { a: 'amp.attackSeconds', d: 'amp.decaySeconds', s: 'amp.sustain', r: 'amp.releaseSeconds', weich: true, ...(los ? { los: 'sample.releaseLayer' } : {}) } },
  spiel: { kennung: 'spiel', name: 'Spiel', symbol: 'klaviatur', bild: 'spiel', regler: ['pitch.transposeSemitones', 'glide.seconds', 'sample.velocity'],
    r: { lage: 'pitch.transposeSemitones', gleiten: 'glide.seconds', anschlag: 'sample.velocity', weich: true, laut: anschlagLaut } },
  // Das Vibrato wächst ab einer Viertelsekunde über fünf Achtel an (`versatz` in `probenspiel.rs`).
  vibrato: { kennung: 'vibrato', name: 'Vibrato', symbol: 'vibrato', bild: 'vibrato', aus: (w) => w('vibrato.cents') < 0.05, regler: ['vibrato.cents', 'vibrato.rateHz'],
    r: { tiefe: 'vibrato.cents', tempo: 'vibrato.rateHz', einsatzS: 0.25, rampeS: 0.625, form: 'sinus' } },
});
/** Der Pegel im Gerät steht nicht neben dem der Spur: Zwei Lautstärken nebeneinander versteht niemand. Fahrten erreichen ihn weiter. */
export const BANK_OHNE = Object.freeze(['amp.levelDb']);
/** Diese beiden sind groß: wie kräftig gespielt wird, und wie offen es klingt. */
export const BANK_HAUPT = Object.freeze(['sample.dynamics', 'filter.baseHz']);
/** Kurze Namen, wie sie auf dem Glas stehen. */
export const BANK_NAMEN = Object.freeze({ 'sample.players': 'Spieler', 'sample.motion': 'Schweben', 'sample.sizeSemitones': 'Körper', 'vibrato.cents': 'Tiefe', 'vibrato.rateHz': 'Tempo',
  'sample.releaseLayer': 'Lösen', pegelDb: 'Pegel' });
