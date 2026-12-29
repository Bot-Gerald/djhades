// Das Rechnen des Reiters „Ideen“: Arpeggio, Akkordfolge und Umwandeln. Rein: keine DOM, kein Draht, kein Zufall ohne Saat.
import { neueNote, tickVon } from './geraet-noten.js';
import { stufeSchieben, stufeVon, tonVonStufe } from './tonart.js';

export const TAKT = 3840;
/** Die Formen in der Reihenfolge der Knöpfe. `poly`: braucht eine mehrstimmige Spur. */
export const FORMEN = Object.freeze([
  { id: 'grund', name: 'Grundton', hinweis: 'nur der Grundton jedes Akkords, als Bass; ab zwei Oktaven springt er' },
  { id: 'auf', name: 'Auf', hinweis: 'vom tiefsten zum höchsten Ton' },
  { id: 'ab', name: 'Ab', hinweis: 'vom höchsten zum tiefsten Ton' },
  { id: 'aufab', name: 'Auf und ab', hinweis: 'hin und zurück, ohne die Enden doppelt' },
  { id: 'gespielt', name: 'Wie gespielt', hinweis: 'in der Reihenfolge, in der die Töne gelegt wurden' },
  { id: 'zufall', name: 'Zufall', hinweis: 'gewürfelt mit fester Saat: dieselbe Saat, dieselbe Folge' },
  { id: 'block', name: 'Stöße', hinweis: 'der ganze Akkord auf jedem gemalten Schritt', poly: true },
  { id: 'halten', name: 'Liegen', hinweis: 'der ganze Akkord liegt bis zum nächsten: Fläche oder Chorsatz', poly: true },
]);

export const RATEN = Object.freeze([{ id: 4, name: '1/4' }, { id: 8, name: '1/8' }, { id: 16, name: '1/16' }, { id: 32, name: '1/32' }]);
export const rateTicks = (rate, triole) => (TAKT / rate) * (triole ? 2 / 3 : 1);

/** Kleiner Zufall mit Saat: dieselbe Saat, dieselbe Folge, auf jedem Rechner. */
export function wuerfel(saat) {
  let a = (saat | 0) || 1;
  return () => {
    a = (a + 0x6D2B79F5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Die Tonfolge einer Form über `oktaven` Oktaven (ohne Zufall, der zieht je Schritt). */
export function tonFolge(toene, form, oktaven = 1) {
  const satz = [...new Set(toene)], sortiert = form === 'gespielt' ? satz : [...satz].sort((a, b) => a - b);
  const reihe = [];
  for (let o = 0; o < oktaven; o++) for (const t of sortiert) if (!reihe.includes(t + 12 * o)) reihe.push(t + 12 * o);
  if (form === 'gespielt') return reihe;
  reihe.sort((a, b) => a - b);
  if (form === 'ab') return reihe.reverse();
  if (form === 'aufab' && reihe.length > 2) return [...reihe, ...reihe.slice(1, -1).reverse()];
  return reihe;
}

/** Setzt einen Akkord so um, dass er dem vorigen am nächsten liegt (kleinste Summe der Wege): Die Stimmen gehen Schritte statt
 * Sprünge. Ohne vorigen bleibt er, wie er ist. */
export function stimmfuehrung(vorher, toene) {
  if (!vorher?.length || !toene?.length) return [...toene];
  const alt = [...vorher].sort((a, b) => a - b), mitte = alt.reduce((s, t) => s + t, 0) / alt.length;
  const basis = [...new Set(toene)].sort((a, b) => a - b);
  let best = basis, wert = Infinity;
  for (let lage = -2; lage <= 2; lage++) for (let dreh = 0; dreh < basis.length; dreh++) {
    const v = basis.map((t, i) => t + 12 * (lage + (i < dreh ? 1 : 0))).sort((a, b) => a - b);
    const weg = v.reduce((s, t, i) => s + Math.abs(t - (alt[Math.min(i, alt.length - 1)] ?? mitte)), 0)
      + 0.2 * Math.abs(v.reduce((s, t) => s + t, 0) / v.length - mitte);
    if (weg < wert - 1e-9) { wert = weg; best = v; }
  }
  return best;
}

/**
 * Das Arpeggio als Wunschnoten.
 * @param {{ folge: number[][], teilTicks: number, laenge: number, form: string, oktaven: number, rate: number, triole: boolean,
 *   dauer: number, schwung: number, malung: number[], saat: number, lage: number, fuehren: boolean }} w
 *   `folge`: je Teil des Bereichs ein Akkord (leer = Pause), `teilTicks` ihre Länge; `dauer` und `schwung` in Prozent;
 *   `malung`: die gemalte Reihe, je Schritt Anschlag 0 (Pause) bis 127, läuft in eigener Länge um.
 */
export function arpeggio(w) {
  const schritt = rateTicks(w.rate, w.triole), aus = [], zufall = wuerfel(w.saat ?? 1);
  const malung = w.malung?.length ? w.malung : [100];
  const heben = 12 * (w.lage ?? 0);
  let vorher = null;
  const satz = (w.folge ?? []).map((akkord) => {
    if (!akkord?.length) return [];
    // Die Stimmführung dreht den Akkord; ein Bass begänne dann nicht auf dem Grundton.
    const t = w.form === 'grund' ? [Math.min(...akkord)] : w.fuehren ? stimmfuehrung(vorher, akkord) : [...akkord];
    vorher = t;
    return t.map((x) => x + heben).filter((x) => x >= 0 && x <= 127);
  });
  if (!satz.length) return aus;
  const teilVon = (tick) => Math.floor(tick / w.teilTicks + 1e-9) % satz.length;
  if (w.form === 'halten') {
    for (let t = 0; t < w.laenge - 1; t += w.teilTicks) {
      const akkord = satz[teilVon(t)], i = Math.round(t / w.teilTicks);
      // Derselbe Akkord liegt weiter, statt neu anzusetzen.
      if (i > 0 && t % (4 * TAKT) !== 0 && akkord.join() === satz[teilVon(t - w.teilTicks)].join()) {
        const ende = Math.min(w.laenge, t + w.teilTicks);
        for (const n of aus) if (n.start + n.voll >= t - 1) { n.voll = ende - n.start; }
        continue;
      }
      const ende = Math.min(w.laenge, t + w.teilTicks);
      for (const ton of [...new Set(tonFolge(akkord, 'auf', w.oktaven))].slice(0, 8)) aus.push({ start: t, voll: ende - t, ton, staerke: malung[0] || 96 });
    }
    return aus.map(({ start, voll, ton, staerke }) => ({ start, dauer: Math.max(60, Math.round(voll * Math.min(100, w.dauer) / 100)), ton, staerke }));
  }
  let zaehler = 0, teil = -1, letzter = null;
  const n = Math.ceil(w.laenge / schritt - 1e-9);
  for (let i = 0; i < n; i++) {
    const t = i * schritt, jetzt = Math.floor(t / w.teilTicks + 1e-9);
    if (jetzt !== teil) { teil = jetzt; zaehler = 0; }
    const staerke = malung[i % malung.length], akkord = satz[teilVon(t)];
    if (!staerke || !akkord.length) continue;
    const versatz = i % 2 === 1 && !w.triole && w.rate > 4 ? schritt * 0.5 * (w.schwung ?? 0) / 100 : 0;
    const start = Math.round(t + versatz);
    if (start >= w.laenge) continue;
    const dauer = Math.max(20, Math.min(w.laenge - start, Math.round(schritt * (w.dauer ?? 60) / 100)));
    if (w.form === 'block') {
      for (const ton of tonFolge(akkord, 'auf', w.oktaven).slice(0, 8)) aus.push({ start, dauer, ton, staerke });
      continue;
    }
    const reihe = tonFolge(akkord, w.form === 'zufall' ? 'auf' : w.form, w.oktaven);
    let ton;
    if (w.form === 'zufall') {
      do ton = reihe[Math.floor(zufall() * reihe.length)]; while (ton === letzter && reihe.length > 1);
      letzter = ton;
    } else ton = reihe[zaehler % reihe.length];
    zaehler += 1;
    aus.push({ start, dauer, ton, staerke });
  }
  return aus;
}

/** Wunschnoten als Noten des Projekts ab `von`; `wiederholen` füllt bis `bis` in ganzen Durchgängen. */
export function alsNoten(wunsch, { spur, von = 0, laenge, bis = null, modus = 'gate', kennung }) {
  const aus = [], ende = bis ?? von + laenge;
  for (let ab = von; ab < ende - 1e-6; ab += laenge) for (const w of wunsch) {
    const start = ab + w.start;
    if (start >= ende) continue;
    aus.push(neueNote({ id: kennung(), trackId: spur, startTick: start, dauerTicks: Math.max(1, Math.min(w.dauer, ende - start)),
      pitch: w.ton, velocity: Math.max(1, Math.min(127, Math.round(w.staerke))), mode: modus }));
  }
  return aus;
}

// ── Malvorlagen ───────────────────────────────────────────────────────────────────────────────────────────────────────

/** Eine Reihe aus Zeichen: `X` Akzent, `x` an, `o` leise, `.` Pause. */
export const reiheAus = (zeile) => [...zeile].map((z) => ({ x: 96, X: 124, o: 62, '.': 0 })[z] ?? 0);
/** Verteilt `k` Schläge so gleichmäßig wie möglich auf `n` Schritte. */
export const verteilt = (k, n, dreh = 0) => Array.from({ length: n }, (_, i) => ((((i + dreh) * k) % n) < k ? (i === 0 ? 124 : 96) : 0));
export const MALVORLAGEN = Object.freeze([
  { id: 'gerade', name: 'Gerade', reihe: reiheAus('XoxoXoxoXoxoXoxo') },
  { id: 'gegen', name: 'Gegen den Schlag', reihe: reiheAus('..X...X...X...X.') },
  { id: 'rollend', name: 'Rollend', reihe: reiheAus('.oxX.oxX.oxX.oxX') },
  { id: 'galopp', name: 'Galopp', reihe: reiheAus('X.xxX.xxX.xxX.xx') },
  { id: 'dreidreizwei', name: '3 + 3 + 2', reihe: reiheAus('X..x..x.X..x..x.') },
  { id: 'fuenf', name: 'Fünf gegen acht', reihe: verteilt(5, 8) },
  { id: 'sieben', name: 'Sieben gegen sechzehn', reihe: verteilt(7, 16) },
  { id: 'anstieg', name: 'Anschwellen', reihe: [44, 50, 56, 62, 68, 74, 80, 86, 90, 96, 102, 107, 112, 117, 122, 127] },
]);

// ── Umwandeln ─────────────────────────────────────────────────────────────────────────────────────────────────────────

const anfang = (n) => tickVon(n.start), laengeVon = (n) => Math.max(1, tickVon(n.duration));
const zeit = (tick) => ({ tick: Math.max(0, Math.round(tick)), subTick: 0 });
const mit = (n, { start, dauer, ton, staerke }) => {
  const neu = { ...n };
  if (start !== undefined) { neu.start = start; neu.originalStart = null; }
  if (dauer !== undefined) neu.duration = zeit(Math.max(1, dauer));
  if (ton !== undefined) neu.pitch = ton;
  if (staerke !== undefined) neu.velocity = Math.max(1, Math.min(127, Math.round(staerke)));
  return neu;
};
const HOCH = 'Ein Ton läge außerhalb des Tonumfangs', LEER = 'Hier stehen noch keine Noten';
function toene(noten, rechne) {
  const setzen = noten.map((n) => mit(n, { ton: rechne(n.pitch) })).filter((n, i) => n.pitch !== noten[i].pitch);
  return setzen.some((n) => n.pitch < 0 || n.pitch > 127) ? { gesperrt: HOCH } : { weg: [], setzen };
}
/** Schlagstärke einer Stelle im Takt: die Eins trägt am meisten, Zweiunddreißigstel am wenigsten. */
function gewichtDerStelle(tick) {
  const t = ((tick % TAKT) + TAKT) % TAKT;
  for (const [g, r] of [[6, 3840], [5, 1920], [4, 960], [3, 480], [2, 240], [1, 120]]) if (t % r === 0) return g;
  return 0;
}
const gruppen = (noten) => {
  const m = new Map();
  for (const n of noten) { const t = anfang(n); if (!m.has(t)) m.set(t, []); m.get(t).push(n); }
  return [...m.entries()].sort((a, b) => a[0] - b[0]);
};

/** Die Umwandlungen. Jede bekommt `(noten, { von, bis, tonart, raster, kennung })` und wirkt im Bereich `von` bis `bis`. */
export const UMWANDELN = Object.freeze({
  links: (n, o) => UMWANDELN.schieben(n, { ...o, um: -(o.raster ?? 240) }),
  rechts: (n, o) => UMWANDELN.schieben(n, { ...o, um: o.raster ?? 240 }),
  schieben(noten, { von, bis, um }) {
    const l = bis - von;
    return { weg: [], setzen: noten.map((n) => mit(n, { start: { tick: von + ((((anfang(n) + um - von) % l) + l) % l), subTick: n.start?.subTick ?? 0 } })) };
  },
  spiegeln(noten, { tonart }) {
    const hoch = Math.max(...noten.map((n) => n.pitch)), tief = Math.min(...noten.map((n) => n.pitch));
    if (!tonart) return toene(noten, (t) => hoch + tief - t);
    const a = stufeVon(tonart, hoch).stufe + stufeVon(tonart, tief).stufe;
    return toene(noten, (t) => tonVonStufe(tonart, a - stufeVon(tonart, t).stufe));
  },
  rueckwaerts: (noten, { von, bis }) => ({ weg: [], setzen: noten.map((n) => {
    const d = Math.min(laengeVon(n), bis - anfang(n));
    return mit(n, { start: zeit(von + bis - anfang(n) - d), dauer: d });
  }) }),
  stufehoch: (noten, { tonart }) => toene(noten, (t) => (tonart ? stufeSchieben(tonart, t, 1) : t + 1)),
  stufetief: (noten, { tonart }) => toene(noten, (t) => (tonart ? stufeSchieben(tonart, t, -1) : t - 1)),
  oktavehoch: (noten) => toene(noten, (t) => t + 12),
  oktavetief: (noten) => toene(noten, (t) => t - 12),
  /** Doppelt so schnell: die Figur steht danach zweimal im Bereich. */
  doppelt(noten, { von, bis, kennung }) {
    if (noten.some((n) => laengeVon(n) < 40)) return { gesperrt: 'Kürzer geht nicht mehr' };
    const halb = (bis - von) / 2;
    const setzen = noten.map((n) => mit(n, { start: zeit(von + (anfang(n) - von) / 2), dauer: laengeVon(n) / 2 }));
    return { weg: [], setzen: [...setzen, ...setzen.map((n) => ({ ...n, id: kennung(), start: zeit(anfang(n) + halb) }))] };
  },
  /** Halb so schnell: die erste Hälfte füllt den Bereich. */
  halb(noten, { von, bis }) {
    const weg = [], setzen = [];
    for (const n of noten) {
      const start = von + (anfang(n) - von) * 2;
      if (start >= bis) weg.push(n.id); else setzen.push(mit(n, { start: zeit(start), dauer: Math.min(bis - start, laengeVon(n) * 2) }));
    }
    return { weg, setzen };
  },
  /** Verdichten: teilt die größten Lücken mit einem leiseren Durchgangston. Jeder Klick füllt die nächstkleineren. */
  dichter(noten, { von, bis, tonart, kennung }) {
    const g = gruppen(noten), paare = g.map(([t, n], i) => ({ t, n: n.at(-1), folge: g[i + 1]?.[1].at(-1) ?? g[0][1].at(-1), l: (g[i + 1]?.[0] ?? bis) - t }));
    const gross = Math.max(...paare.map((p) => p.l));
    if (gross < 240) return { gesperrt: 'Dichter geht nicht mehr' };
    const setzen = [];
    for (const p of paare) {
      if (p.l < gross * 0.75) continue;
      // Auf das Sechzehntel gerundet, bei kleinen Lücken auf das Zweiunddreißigstel.
      const r = p.l >= 480 ? 240 : 120, mitte = p.t + Math.max(r, Math.round(p.l / 2 / r) * r);
      if (mitte >= p.t + p.l || mitte >= bis) continue;
      const ziel = p.folge.pitch, ton = !tonart ? p.n.pitch
        : p.n.pitch === ziel ? stufeSchieben(tonart, ziel, 1)
        : tonVonStufe(tonart, Math.round((stufeVon(tonart, p.n.pitch).stufe + stufeVon(tonart, ziel).stufe) / 2));
      setzen.push({ ...mit(p.n, { start: zeit(mitte), dauer: Math.min(laengeVon(p.n), p.t + p.l - mitte), ton, staerke: p.n.velocity * 0.7 }), id: kennung() });
      if (laengeVon(p.n) > mitte - p.t) setzen.push(mit(p.n, { dauer: mitte - p.t }));
    }
    void von;
    return { weg: [], setzen };
  },
  /** Ausdünnen: nimmt das schwächste Viertel heraus, zuerst leise Noten auf leichten Zählzeiten; die erste bleibt. */
  duenner(noten) {
    const g = gruppen(noten);
    if (g.length < 2) return { gesperrt: 'Dünner geht nicht mehr' };
    const reihe = g.slice(1).map(([t, n], i) => ({ n, w: gewichtDerStelle(t) + Math.max(...n.map((x) => x.velocity)) / 64 + (i % 2) * 1e-3 })).sort((a, b) => a.w - b.w);
    return { weg: reihe.slice(0, Math.max(1, Math.round(g.length / 4))).flatMap((r) => r.n.map((n) => n.id)), setzen: [] };
  },
});

export function umwandeln(art, noten, optionen) {
  if (!noten?.length) return { gesperrt: LEER };
  return UMWANDELN[art](noten, optionen);
}
