// Filterbilder mit einem Streifen am Takt: oben das Filter wie bei den anderen Geräten, darunter in demselben Glas, was dieser Klang
// über einen Schlag tut.
//
//   federfilter   Lethe: oben im Streifen die Ecke des Filters, unten der gespielte Ton, dazwischen die Obertöne, die hindurchgehen.
//                 Wackelt der LFO, wackelt dieser Körper wie ein Gummi. Dahinter liegt die Kick.
import { abfall } from './einfach-modell.js';
import { anschlagLaut } from './geraet-bild-bank.js';
import { hzZuX, klemme, tonfolgeOkt } from './geraet-klangbild.js';
import { LFO_JE_TAKT, bildAnmelden, bildVon, bildWerkzeug as W, federRest } from './geraet-modulbild.js';
import { hatZufall, klingt } from './noten-wurf.js';
import { schwungStelle, schwungVon } from './schwung-stelle.js';
import { schlagModell } from './trommel-modell.js';

const { UNTEN, satt, haar, schrift, jetztPunkt, rgba, beruehrt } = W;
export const SCHLAG = 960, TAKT = 4 * SCHLAG;
const log2 = Math.log2, LN6 = Math.log(6), A4 = log2(440);
const rest = (a, b) => ((a % b) + b) % b;

// ── Was gespielt wird ───────────────────────────────────────────────────────────────────────────────────────────

const KICK_KLANG = new Set(['kick', 'drumkick', 'vcokick']);
/** Die Kick des Sequenzers, dem diese Spur gehört: erst, was als Kick gebaut ist, sonst, was so heißt; `null` ohne eine. */
export function kickSpur(projekt, spurId) {
  const besitzer = [projekt?.globalSequencer, ...(projekt?.decks ?? [])].find((s) => s?.trackIds?.includes(spurId));
  const jeId = new Map((projekt?.tracks ?? []).map((t) => [t.id, t])), andere = (besitzer?.trackIds ?? []).filter((id) => id !== spurId).map((id) => jeId.get(id)).filter(Boolean);
  return andere.find((t) => KICK_KLANG.has(t.content?.instrument?.name)) ?? andere.find((t) => /kick/i.test(t.name ?? '')) ?? null;
}

/**
 * Die Noten einer Spur so, wie sie klingen: mit dem Schwung des Musters, der Reihe nach, und davor alle noch einmal, weil das Muster
 * im Kreis läuft.
 * @param {number|null} [runde] die wievielte Runde des Musters (ab 0): Was der Zufall in ihr auslässt, fehlt. `null`: nicht bekannt,
 *   dann stehen alle da.
 * @returns {{ noten: { an: number, aus: number, ton: number, kraft: number, gleich?: object }[], laenge: number, kick: number[],
 * zufall: boolean }} in Ticks; `gleich`: dieselbe Note im Umlauf danach; `zufall`: Eine andere Runde kann anders klingen
 */
export function spielVon(muster, spurId, kickId = null, runde = 0) {
  const laenge = Number(muster?.length?.tick) || TAKT, schwung = schwungVon(muster), saat = muster?.groove?.seed ?? 0;
  const stelle = (spur) => { const anteil = schwung.tracks?.[spur] ?? 1; return (t) => schwungStelle(t, schwung, anteil); };
  const dran = (n, r) => runde === null || klingt(n, saat, Math.max(0, r));
  const wo = stelle(spurId), eigene = [], davor = [], kick = [], woKick = stelle(kickId);
  let zufall = false;
  for (const n of muster?.notes ?? []) {
    const an = n.start?.tick ?? 0, meine = n.trackId === spurId;
    if (!meine && !(kickId && n.trackId === kickId)) continue;
    zufall ||= hatZufall(n);
    if (!meine) { if (dran(n, runde)) kick.push(woKick(an)); continue; }
    const q = { an: wo(an), aus: wo(an + (n.duration?.tick ?? 0)), ton: n.pitch, kraft: n.velocity };
    if (dran(n, runde)) eigene.push(q);
    if (dran(n, runde - 1)) davor.push({ ...q, an: q.an - laenge, aus: q.aus - laenge, gleich: q });
  }
  for (const l of [davor, eigene]) l.sort((a, b) => a.an - b.an || a.ton - b.ton);
  kick.sort((a, b) => a - b);
  return { noten: [...davor, ...eigene], laenge, kick, zufall };
}
/** Ohne Noten zeigt der Streifen einen Ton: So sieht man auch dort, was die Regler tun. */
const BEISPIEL = Object.freeze({ noten: Object.freeze([Object.freeze({ an: 0, aus: 0.75 * SCHLAG, ton: 36, kraft: 100 })]), laenge: TAKT, kick: Object.freeze([]) });

// ── Lethe, Wert für Wert ────────────────────────────────────────────────────────────────────────────────────────

/** Startphase bei jeder Note: Jeder nicht gebundene Ton beginnt in Ruhe, ohne den Rest des vorigen (`beginnt_neu`). */
const beginntNeu = (w) => Math.round(w('lethe.phaseMode') || 0) > 4 && Math.round(w('lethe.glideMode') || 0) !== 2;
/** Der LFO von Lethe: Perioden je Takt, ob er überhaupt etwas bewegt und ob man seine Phase kennt. */
export function letheLfo(w, bpm, hat = () => true) {
  const taktS = 240 / bpm, je = LFO_JE_TAKT[Math.round(w('lethe.lfoSync') || 0)] || (w('lethe.lfoRateHz') || 0) * taktS;
  const form = Math.round(w('lethe.lfoWave') || 0), neustart = Math.round(w('lethe.lfoRestart') || 0) || (beginntNeu(w) ? 1 : 0);
  const filter = Math.abs(w('lethe.lfoFilter') || 0), ton = Math.abs(w('lethe.lfoPitch') || 0);
  // Frei läuft er mit seiner Stimme weiter, und nur eine neue nach Stille beginnt bei null (`starte_lfo` in `lethe.rs`); Zufall und
  // Rauschen würfelt die Engine. Dann steht hier nur, wie weit er ausschlägt.
  return { je, form, neustart, filter, ton, wirkt: filter > 0.004 || ton > 0.004, bekannt: neustart > 0 && form < 2, feder: hat('lethe.lfoDamping') ? federRest(w('lethe.lfoDamping') || 0) : 1 };
}
/** So viele Ticks zeigt der Streifen: einen Schlag; bei einem langsameren LFO den Takt oder so viele, dass einer hineinpasst. */
export const spanneVon = (lfo) => (!lfo.wirkt || lfo.je >= 3.99 ? SCHLAG : lfo.je >= 0.99 ? TAKT : lfo.je >= 0.49 ? 2 * TAKT : 4 * TAKT);

/** Steht der Verstärker auf Tor, ist ein Ton so viele Sekunden nach seinem Ende ganz verklungen (−120 dB, `ruht` in `lethe.rs`). */
const TOR_STILL_S = 0.0173;
/** Eine Hülle, wie `lethe.rs` sie rechnet: Sie steigt auf 1,2 zu und wendet bei 1. */
function huelle(a, d, s, r) {
  let h = 0, stufe = 0;
  return {
    an(neu) { stufe = 1; if (neu) h = 0; }, aus() { if (stufe) stufe = 3; }, steht: () => stufe > 0,
    weiter(dt) {
      if (stufe === 1) {
        // Bis zur Wende bei 1 bleibt so viel Zeit; was vom Schritt übrig ist, fällt schon ab.
        const tau = Math.max(1e-4, a) / LN6, bis = h < 1 ? tau * Math.log((1.2 - h) / 0.2) : 0;
        if (dt < bis) { h = 1.2 + (h - 1.2) * Math.exp(-dt / tau); return h; }
        [h, stufe, dt] = [1, 2, dt - bis];
      }
      if (stufe === 2) h = s + (h - s) * Math.exp(-dt / Math.max(1e-4, d));
      else if (stufe === 3) { h *= Math.exp(-dt / Math.max(1e-4, r)); if (h < 1e-5) { h = 0; stufe = 0; } }
      return h;
    },
  };
}

/**
 * Was Lethe zwischen `von` und `von + spanne` (Ticks im Muster) aus diesen Noten macht.
 * @param {(id: string) => number} w Reglerwerte
 * @param {{ an, aus, ton, kraft }[]} noten der Reihe nach, auch die davor
 * @param {number} versatz so viele Ticks liegt das Muster im laufenden Stück weiter hinten (LFO am Takt)
 * @returns {{ n: number, ecke: Float32Array, ton: Float32Array, pegel: Float32Array, eckeWeit: Float32Array, tonWeit: Float32Array }}
 * je Stelle Filterecke und Ton als Zweierlogarithmus der Hertz, der Pegel (0 bis 1) und, wenn die Phase des LFO nicht bekannt ist,
 * wie weit er beide verschiebt (sonst 0)
 */
export function letheLauf(w, noten, { von, spanne, bpm, versatz = 0, hat = () => true, stellen = 0 }) {
  const jeS = bpm * 16, n = stellen || Math.min(960, Math.max(240, Math.ceil(spanne / jeS * 1000)));
  const aus = { n, ecke: new Float32Array(n + 1), ton: new Float32Array(n + 1), pegel: new Float32Array(n + 1), eckeWeit: new Float32Array(n + 1), tonWeit: new Float32Array(n + 1) };
  const lfo = letheLfo(w, bpm, hat), jeTick = lfo.je / TAKT, eigen = Math.round(w('lethe.filterEnvMode') || 0) === 1, tor = Math.round(w('lethe.vcaMode') || 0) === 1;
  const h = huelle(w('lethe.attackSeconds'), w('lethe.decaySeconds'), w('lethe.sustain'), w('lethe.releaseSeconds'));
  const f = eigen ? huelle(w('lethe.filterAttackSeconds'), w('lethe.filterDecaySeconds'), w('lethe.filterSustain'), w('lethe.filterReleaseSeconds')) : null;
  const basis = log2(Math.max(20, w('filter.baseHz'))), hub = w('lethe.envOctaves') || 0, akzentMenge = w('lethe.accent') || 0, dyn = klemme(w('lethe.velocityAmount') || 0, 0, 1);
  const stimmung = w('lethe.tuneSemitones') || 0, tonhub = w('lethe.pitchEnvSemitones') || 0, tonzeit = Math.max(1e-3, w('lethe.pitchEnvSeconds') || 0.001);
  const gleitart = Math.round(w('lethe.glideMode') || 0), gleitzeit = Math.max(1e-3, w('lethe.glideSeconds') || 0), neu = beginntNeu(w);
  // Vom Anschlag an, der in den Streifen hineinklingt; die zwei Noten davor geben Ton und Hülle ihren Anfang.
  let naechste = 0;
  while (naechste < noten.length && noten[naechste].an <= von) naechste += 1;
  naechste = Math.max(0, naechste - 2);
  let note = null, ab = 0, seitT = 0, phase = 0, phaseT = 0, akzent = 0, dynH = 1, dynP = 1, gate = 0;
  let t = noten[naechste] ? Math.min(von, noten[naechste].an) : von;
  const schlage = (k) => {
    const gebunden = note && note.aus > k.an && h.steht();
    // Ist der Ton davor ganz verklungen, beginnt eine neue Stimme: beide Hüllen von null, und nichts, von dem sie gleiten könnte.
    const still = !note || (tor ? k.an - note.aus > TOR_STILL_S * jeS : !h.steht());
    // Gebunden laufen Hüllen, Tonhub und LFO weiter; der Ton gleitet, außer Gleiten steht auf Aus.
    const gleitet = gebunden ? gleitart !== 0 : gleitart === 2 && !still;
    ab = gleitet ? note.ton + ab - k.ton : 0;
    note = k;
    if (lfo.neustart === 2) { phase = (k.an + versatz) * jeTick; phaseT = k.an; }
    if (gebunden) return;
    h.an(neu || still); f?.an(neu || still);
    seitT = k.an;
    if (lfo.neustart === 1) { phase = 0; phaseT = k.an; }
    akzent = k.kraft >= 120 ? akzentMenge : 0;
    dynP = dyn >= 0.001 ? (k.kraft / 100) ** (1.4 * dyn) : 1;
    dynH = dyn >= 0.001 ? (k.kraft / 100) ** (0.5 * dyn) : 1;
  };
  const rechne = (bis) => {
    // Alle Anschläge und Enden bis hierher, jedes an seiner Stelle.
    for (;;) {
      const k = noten[naechste], ende = note && gate ? note.aus : Infinity, ziel = Math.min(bis, k ? k.an : Infinity, ende);
      const dt = Math.max(0, ziel - t) / jeS;
      if (dt > 0) { h.weiter(dt); f?.weiter(dt); ab *= Math.exp(-dt / gleitzeit); t = ziel; }
      if (k && k.an <= bis && k.an <= ende) { schlage(k); gate = 1; naechste += 1; continue; }
      if (ende <= bis) { gate = 0; h.aus(); f?.aus(); continue; }
      return;
    }
  };
  for (let i = 0; i <= n; i += 1) {
    const hier = von + spanne * i / n;
    rechne(hier);
    if (!note) { aus.ecke[i] = basis; aus.ton[i] = NaN; continue; }
    const seit = (hier - seitT) / jeS, umlaeufe = (hier - seitT) * jeTick, federt = lfo.feder < 1 ? lfo.feder ** Math.max(0, umlaeufe) : 1;
    const l = lfo.bekannt ? federt * schwingt(lfo.form, phase + (hier - phaseT) * jeTick) : 0;
    const pegel = h.weiter(0), e = f ? f.weiter(0) : pegel, ton = note.ton + ab + stimmung;
    aus.pegel[i] = (tor ? gate : pegel) * dynP;
    aus.ecke[i] = klemme(basis + (hub * dynH + 2 * akzent) * e + tonfolgeOkt('lethe', w, ton) + lfo.filter * l, 4.33, 14.14);
    aus.ton[i] = A4 + (ton - 69 + tonhub * Math.exp(-seit / tonzeit) + lfo.ton * l) / 12;
    if (!lfo.bekannt) { aus.eckeWeit[i] = lfo.filter * federt; aus.tonWeit[i] = lfo.ton * federt / 12; }
  }
  return aus;
}
/** Dreieck (ab null steigend) oder Rechteck an der Phase `u`. */
function schwingt(form, u) {
  const p = u - Math.floor(u);
  if (form === 1) return p < 0.5 ? 1 : -1;
  return p < 0.25 ? 4 * p : p < 0.75 ? 2 - 4 * p : 4 * p - 4;
}

// ── Der Streifen im Glas ────────────────────────────────────────────────────────────────────────────────────────

/** Unter dieser Höhe des Glases bleibt das Filter allein. */
const AB_HOEHE = 150;
const streifen = (z, anteil) => (z.h >= AB_HOEHE ? Math.round(z.h * anteil) : 0);
/** Dasselbe `z`, so hoch wie der obere Teil. */
const oben = (z, anteil) => { const h = streifen(z, anteil); return h ? { ...z, h: z.h - h } : z; };
/** Rechts neben der Zeit stehen ihre Länge und die Höhen: Keine Linie läuft durch ein Wort. */
const RAND = 46;
/** Dasselbe `z`, so breit wie die Zeit; `rechts` enden die Worte daneben. */
const neben = (z) => ({ ...z, b: z.b - RAND, rechts: z.b - 4 });
/** Ob das Stück läuft oder der Klang noch zu sehen ist: Dann steht der Streifen am Takt, nicht am Anfang. */
const amTakt = (z) => z.live.lebt || z.merke.laeuft === true;
/** Das Bild `grund` und darunter, `anteil` hoch, der Streifen `s`: Er bekommt sein Feld `{ y, h }` dazu. */
function mitStreifen(grund, anteil, s) {
  const b = bildVon(grund);
  const feld = (z) => { const h = streifen(z, anteil); return h ? { y: z.h - h + 6, h: h - 6 - UNTEN } : null; };
  return {
    ...b, nimm: s.nimm, gegen: s.gegen, lauf: true,
    raster(g, z) { b.raster(g, oben(z, anteil)); const f = feld(z); if (f) { haar(g, 0, f.y - 5, z.b, f.y - 5, z.f.gitter); s.raster(g, neben(z), f); } },
    kurve(g, z) { b.kurve(g, oben(z, anteil)); const f = feld(z); if (f) s.kurve(g, neben(z), f); },
    // Schweigt die Spur im laufenden Stück, geht nur der Streifen weiter: Man sieht, wo man ist und dass hier nichts klingt.
    mess(g, z) { if (z.live.lebt) b.mess(g, oben(z, anteil)); const f = feld(z); if (f) s.mess(g, neben(z), f); },
    jetzt(g, z) { if (z.live.lebt) b.jetzt(g, oben(z, anteil)); const f = feld(z); if (f) s.jetzt(g, neben(z), f); },
    griffe(z) {
      const f = feld(z), eigene = f && s.griffe ? s.griffe(neben(z), f) : [];
      return [...b.griffe(oben(z, anteil)).map((q) => (eigene.length ? { ...q, bereich: [0, f.y - 5] } : q)), ...eigene.map((q) => ({ ...q, bereich: [f.y - 5, z.h] }))];
    },
  };
}

// ── Feder ───────────────────────────────────────────────────────────────────────────────────────────────────────

/** Diese Regler formen die Ecke, diese den Ton: Unter der Hand wird ihre Linie hell. */
const STELLT_ECKE = ['filter.baseHz', 'filter.keyTrack', 'lethe.envOctaves', 'lethe.lfoFilter', 'lethe.filterAttackSeconds', 'lethe.filterDecaySeconds', 'lethe.filterSustain', 'lethe.filterReleaseSeconds'];
const STELLT_TON = ['lethe.tuneSemitones', 'lethe.pitchEnvSemitones', 'lethe.pitchEnvSeconds', 'lethe.lfoPitch', 'lethe.glideSeconds'];
const STELLT_LFO = ['lethe.lfoRateHz', 'lethe.lfoSync', 'lethe.lfoDamping'];
/** Ab hier (rund −34 dB) hört man die Stimme noch. */
const HOERBAR = 0.02;
/** Die Kick: je Spalte so viele Ticks, und so viele dB ist der Berg hoch. */
const KICK_TICKS = 4, KICK_DB = 36, KICK_HOCH = 0.62;
/** So weit darf ein gemessener Tonanfang neben seiner Note liegen (Ticks). */
const FANG = 110;

/** Das Stück der Zeit, das der Streifen zeigt. Im Lauf das klingende, im Stand das erste mit Noten. */
function fensterVon(z, spanne, s = z.spiel?.noten.length ? z.spiel : BEISPIEL) {
  const m = z.merke;
  if (amTakt(z) && m.fenster !== undefined && m.spanne === spanne) return { spiel: s, nr: m.fenster, versatz: m.versatz ?? 0 };
  const erste = s.noten.find((n) => n.an >= 0) ?? s.noten[0];
  return { spiel: s, nr: Math.max(0, Math.floor(erste.an / spanne)), versatz: 0 };
}
/** Der Ausschnitt in halben Oktaven. Unter der Hand und im Lauf wächst er nur: Dann bewegt sich die Linie, nicht der Maßstab. */
function ausschnitt(z, l) {
  let u = Infinity, o = -Infinity;
  for (let i = 0; i <= l.n; i += 1) {
    if (l.pegel[i] < HOERBAR) continue;
    u = Math.min(u, l.ton[i] - l.tonWeit[i], l.ecke[i] - l.eckeWeit[i]);
    o = Math.max(o, l.ecke[i] + l.eckeWeit[i], l.ton[i]);
  }
  if (!(o > u)) { u = 5.5; o = 10; }
  u = Math.floor(2 * (u - 0.2)) / 2;
  o = Math.max(u + 4, Math.ceil(2 * (Math.min(o, 14.2) + 0.2)) / 2);
  const a = z.merke.achse;
  if (a && (z.zieht || amTakt(z))) { u = Math.min(u, a[0]); o = Math.max(o, a[1]); }
  return (z.merke.achse = [u, o]);
}
const hoehe = (f, a, v) => f.y + (a[1] - klemme(v, a[0], a[1])) / (a[1] - a[0]) * f.h;

/** So viele Stellen rechnet das Bild: eine je zwei Pixel, bei einem langen Streifen eine je fünf Millisekunden. */
const stellenVon = (breite, spanne, bpm) => Math.round(klemme(spanne / (bpm * 16) * 200, breite / 2, 960));
/** Die Höhe jeder Stelle im Streifen. */
const hoehen = (f, a, werte) => werte.map((v) => hoehe(f, a, v));
/** Strecken `[von, bis]` der Stellen, an denen die Stimme zu hören ist. */
function strecken(l) {
  const s = [];
  let ab = -1;
  for (let i = 0; i <= l.n + 1; i += 1) {
    const an = i <= l.n && l.pegel[i] >= HOERBAR;
    if (an && ab < 0) ab = i;
    if (!an && ab >= 0) { if (i - 1 > ab) s.push([ab, i - 1]); ab = -1; }
  }
  return s;
}

/** Die Höhen in Hertz als feine Linien, ihre Zahl rechts daneben. Wo `frei(y)` nein sagt, steht schon ein Wort. */
function hertzlinien(g, z, f, a, frei = () => true) {
  for (const [hz, wort] of [[100, '100'], [1000, '1k'], [10000, '10k']]) {
    const v = log2(hz);
    if (v < a[0] + 0.3 || v > a[1] - 0.3) continue;
    const y = hoehe(f, a, v);
    haar(g, 0, y, z.b, y, z.f.fein);
    if (y > f.y + 18 && frei(y)) schrift(g, z, wort, z.rechts, y + 3, 'right');
  }
}
/** Der Körper: alles zwischen Ton und Filterecke geht hindurch. */
function koerper(g, z, l, s, yEcke, yTon) {
  const x = (i) => z.b * i / l.n;
  g.beginPath();
  for (const [von, bis] of s) {
    g.moveTo(x(von), yEcke[von]);
    for (let i = von + 1; i <= bis; i += 1) g.lineTo(x(i), yEcke[i]);
    for (let i = bis; i >= von; i -= 1) g.lineTo(x(i), yTon[i]);
    g.closePath();
  }
  g.fillStyle = rgba(z.f.licht, satt(0.13));
  g.fill();
}
/** Was die Engine an Ecke und Ton gemessen hat, als weiße Linien im Feld `f`; am Ende der Punkt von jetzt. */
function gemessen(g, z, f) {
  const m = z.merke, a = m.achse;
  if (!m.lauf || !a) return;
  const kopf = m.kopf ?? 0;
  // Hinter der Stelle von jetzt steht noch der Durchgang davor, blass; sie überschreibt ihn.
  if (m.alt?.length && m.altMarke === m.marke) weiss(g, z, f, a, m.lauf, m.alt.filter((q) => q.t > kopf + 12), 0.3, kopf + 12);
  const jetzt = weiss(g, z, f, a, m.lauf, m.neu ?? [], 0.95), q = m.neu?.[m.neu.length - 1];
  if (!q || kopf - q.t > 60) return;
  for (const y of [jetzt.ecke, jetzt.ton]) if (Number.isFinite(y)) jetztPunkt(g, z, z.b * q.t / m.lauf.spanne, y);
}
/** Eine Messung der eigenen Spur; `u`: `{ tick, spiel, bpm }`, `tick` die Stelle im klingenden Muster. */
function nimmLinien(m, d, u) {
  const spanne = m.lauf?.spanne ?? SCHLAG, jeS = u.bpm * 16, innen = d.da ? d.innen : null, lauft = m.laeuft = Number.isFinite(d.tick);
  const o = lauft ? rueckeVor(m, d, u, spanne, (spiel, nr, versatz) => markeVon(spiel, nr, spanne, versatz, m.lauf?.jeTakt ?? 0)) : null;
  let wird = o ? o.wird : haeltAn(m);
  if (!innen || !(innen.filterHz > 0) || !(innen.huelle >= HOERBAR) || !Number.isFinite(innen.seitS)) return wird;
  let t;
  if (o) {
    // Die Innenwerte bringen ihre eigene Stelle mit. Eine Engine von vor Messbild 7 nennt nur, wie lange die Stimme schon klingt:
    // Dann liegt die Messung so weit hinter ihrer Note.
    let genau = innen.tick - o.versatz;
    if (!Number.isFinite(genau)) {
      const geschaetzt = o.hier - innen.seitS * jeS;
      let nah = FANG, an = geschaetzt;
      // Auch die ersten Noten des nächsten Umlaufs: Kurz vor dem Ende des Musters klingt schon seine erste.
      for (const n of o.spiel?.noten ?? []) for (const a of [n.an, n.an + o.spiel.laenge]) { const weit = Math.abs(a - geschaetzt); if (weit < nah) [nah, an] = [weit, a]; }
      genau = an + innen.seitS * jeS;
    }
    t = m.kopf + genau - o.hier;
  } else {
    // Von Hand angespielt, ohne Lauf: ab der ersten Note des Bildes.
    if (innen.anschlaege !== m.anschlaege) m.alt = m.neu = null;
    m.anschlaege = innen.anschlaege;
    const erste = m.lauf ? m.lauf.spiel.noten.find((n) => n.an >= m.lauf.wo.von) ?? null : null;
    t = (erste ? erste.an - m.lauf.wo.von : 0) + innen.seitS * jeS;
    m.kopf = t;
  }
  if (!(t >= 0 && t <= spanne)) return wird || true;
  const ecke = log2(innen.filterHz), ton = innen.tonHz > 0 ? log2(innen.tonHz) : NaN;
  // Misst die Engine über den Rand des Bildes hinaus, wächst das Bild: Keine Spitze steht flach an der Decke.
  if (m.achse && (ecke > m.achse[1] || ecke < m.achse[0] || ton < m.achse[0])) {
    m.achse = [Math.min(m.achse[0], Math.floor(2 * Math.min(ecke, ton || ecke)) / 2), Math.max(m.achse[1], Math.ceil(2 * ecke) / 2)];
    wird = 'neu';
  }
  (m.neu ??= []).push({ t, ecke, ton, an: innen.anschlaege, seit: innen.seitS * jeS });
  return wird || true;
}

const feder = {
  raster(g, z, f) {
    const spanne = spanneVon(letheLfo(z.wert, z.live.bpm, z.hat)), teile = spanne === SCHLAG ? 4 : spanne / SCHLAG;
    for (let i = 1; i <= teile; i += 1) haar(g, z.b * i / teile, f.y, z.b * i / teile, f.y + f.h, i === teile || (teile > 4 && i % 4 === 0) ? z.f.gitter : z.f.fein);
    schrift(g, z, spanne === SCHLAG ? '1/4 Takt' : spanne === TAKT ? '1 Takt' : `${spanne / TAKT} Takte`, z.rechts, f.y + 8, 'right');
  },
  kurve(g, z, f) {
    const lfo = letheLfo(z.wert, z.live.bpm, z.hat), spanne = spanneVon(lfo), m = z.merke;
    if (z.geist) {
      if (!m.lauf || m.lauf.spanne !== spanne || !m.achse) return;
      const alt = letheLauf(z.wert, m.lauf.spiel.noten, { ...m.lauf.wo, hat: z.hat });
      linie(g, z, alt, strecken(alt), hoehen(f, m.achse, alt.ecke), { farbe: z.f.licht, a: 0.34, dick: 1, strich: [2, 3] });
      return;
    }
    const { spiel, nr, versatz } = fensterVon(z, spanne), wo = { von: nr * spanne, spanne, bpm: z.live.bpm, versatz, stellen: stellenVon(z.b, spanne, z.live.bpm) };
    const gelesen = new Map(), l = letheLauf((id) => { const w = z.wert(id); gelesen.set(id, w); return w; }, spiel.noten, { ...wo, hat: z.hat }), a = ausschnitt(z, l), marke = [...gelesen.values()].join();
    // Was die Hand hier ändert, macht die weiße Spur von davor ungültig; ein Zug an der Resonanz lässt sie stehen.
    if (z.zieht && m.lauf?.werte !== marke) m.alt = m.neu = null;
    m.lauf = { ...l, spanne, wo, spiel, nr, jeTakt: lfo.wirkt && lfo.neustart === 2 ? lfo.je : 0, werte: marke };
    hertzlinien(g, z, f, a);
    kickRechnung(g, z, f, spiel, wo);
    const anEcke = beruehrt(z, ...STELLT_ECKE, ...STELLT_LFO), anTon = beruehrt(z, ...STELLT_TON, ...STELLT_LFO);
    const s = strecken(l), yEcke = hoehen(f, a, l.ecke), yTon = hoehen(f, a, l.ton), kick = spiel.kick.find((t) => t >= wo.von && t < wo.von + spanne);
    if (kick !== undefined) {
      // Das Wort steht unten in ihrem Berg oder ganz oben und bleibt dort, bis eine Linie hindurchliefe.
      const ab = z.b * (kick - wo.von) / spanne + 4, plaetze = [f.y + 0.8 * f.h, f.y + 8], stellen = [(ab - 4) / z.b * l.n, (ab + 26) / z.b * l.n].map((v) => klemme(Math.round(v), 0, l.n));
      const frei = (y) => { for (let i = stellen[0]; i <= stellen[1]; i += 1) if (l.pegel[i] >= HOERBAR && [yEcke[i], yTon[i]].some((v) => v > y - 11 && v < y + 4)) return false; return true; };
      if (!frei(plaetze[m.kickWort ??= 0]) && frei(plaetze[1 - m.kickWort])) m.kickWort = 1 - m.kickWort;
      schrift(g, z, 'Kick', ab, plaetze[m.kickWort]);
    }
    koerper(g, z, l, s, yEcke, yTon);
    band(g, z, f, a, l, s, l.ecke, l.eckeWeit);
    band(g, z, f, a, l, s, l.ton, l.tonWeit);
    linie(g, z, l, s, yTon, { farbe: anTon ? z.f.hell : z.f.licht, a: anTon ? 1 : 0.6, dick: anTon ? 1.75 : 1.25 });
    linie(g, z, l, s, yEcke, { farbe: anEcke ? z.f.hell : z.f.licht, a: l.eckeWeit.some((v) => v > 0) ? 0.5 : 1, dick: anEcke ? 2 : 1.5 });
  },
  mess(g, z, f) {
    const k = z.merke.kick;
    if (!k?.gemessen) return;
    // Die Kuppen ihrer Schwingung, gerade verbunden: So steht dort ihre Hülle und keine Treppe. Vor einem Schlag gehört die letzte
    // leise Stelle dazu, sonst stiege er schräg an.
    const n = k.hoch.length, p = [], bei = (i) => k.hoch[i] ?? 0;
    let davor = 0;
    for (let i = 0; i < n; i += 1) {
      const v = k.hoch[i], kuppe = v >= bei(i - 1) && v >= bei(i - 2) && v > bei(i + 1) && v > bei(i + 2);
      let zuvor = v;
      for (let j = i - 8; j < i; j += 1) zuvor = Math.max(zuvor, bei(j));
      const steigt = Math.max(bei(i + 1), bei(i + 2)) > 3 * zuvor + 0.02;
      if (kuppe || steigt || i === 0 || i === n - 1 || i - davor >= 12) { p.push([z.b * (i + 0.5) / n, v]); davor = i; }
    }
    p[0][0] = 0;
    p[p.length - 1][0] = z.b;
    berg(g, z, f, p, { flaeche: 0.15, a: 0.4 });
  },
  jetzt: gemessen,
  nimm: nimmLinien,
  /** Eine Messung der Kick: ihre Hülle, an ihre Stelle im Streifen gelegt. */
  gegen(m, d, bpm) {
    if (!Number.isFinite(d.tick) || !(d.huelleS > 0) || !d.huelleFein) return;
    const spanne = m.lauf?.spanne ?? SCHLAG, n = spanne / KICK_TICKS;
    if (m.kick?.hoch.length !== n) m.kick = { hoch: new Float32Array(n), lauf: new Int32Array(n).fill(-1), gemessen: false };
    const k = m.kick, je = d.huelleS * bpm * 16 / 32;
    for (let i = 0; i < 32; i += 1) {
      // Eine Scheibe zählt an ihrem Ende: Enthält sie schon den Anschlag des nächsten Schlags, gehört sie dorthin.
      const t = d.tick - (31 - i) * je, runde = Math.floor(t / spanne), s = Math.min(n - 1, Math.floor(rest(t, spanne) / KICK_TICKS));
      const v = d.da ? Math.max(Math.abs(d.huelleFein[2 * i]), Math.abs(d.huelleFein[2 * i + 1])) : 0;
      if (k.lauf[s] !== runde) { k.lauf[s] = runde; k.hoch[s] = v; } else k.hoch[s] = Math.max(k.hoch[s], v);
    }
    if (d.da) k.gemessen = true;
  },
  // Am Streifen gezogen, geht die Linie mit der Hand: auf und ab die Ecke des Filters.
  griffe: (z, f) => [{ kennung: 'feder', ids: ['filter.baseHz'], flaeche: true, punkt: { x: z.b / 2, y: null },
    rechne: (s, dx, dy) => [['filter.baseHz', s.w[0] * 2 ** (-dy / f.h * ((z.merke.achse?.[1] ?? 10) - (z.merke.achse?.[0] ?? 5)))]] }],
};

/**
 * Der Kopf im klingenden Muster: wo er steht und welches Stück der Streifen zeigt. Die Messung zählt im Stück, die Noten zählen im
 * Muster; beide liegen ganze Schläge auseinander (`versatz`).
 * @param {(spiel: object|null, nr: number, versatz: number) => string} markeBei was in einem Stück gespielt wird; leer ohne Noten
 * @returns {{ spiel: object|null, versatz: number, hier: number, nr: number, wird: boolean|'neu' }} `hier`: seine Stelle im Muster, `nr`: das
 *   Stück; `wird`: ein neues Stück beginnt, 'neu' mit anderen Noten. `m.gang` zählt die Stücke mit
 */
function rueckeVor(m, d, u, spanne, markeBei) {
  const spiel = u.spiel?.noten.length ? u.spiel : null, laenge = spiel?.laenge ?? TAKT;
  const versatz = SCHLAG * Math.round((d.tick - (u.tick ?? d.tick)) / SCHLAG), hier = d.tick - versatz;
  const nr = rest(Math.floor(hier / spanne), Math.max(1, Math.ceil(laenge / spanne))), kopf = rest(hier, spanne);
  let wird = false;
  if (nr !== m.stueck || m.spanne !== spanne || kopf < m.kopf - spanne / 2) {
    const marke = markeBei(spiel, nr, versatz), gleich = m.spanne === spanne;
    [m.alt, m.altMarke, m.neu] = gleich ? [m.neu, m.marke, null] : [null, '', null];
    // Ein Stück ohne eigene Noten lässt das Bild stehen: Es hat nichts zu zeigen.
    m.fenster = marke === '' && gleich && m.fenster !== undefined ? m.fenster : nr;
    m.stueck = nr;
    wird = true;
    if (marke !== '' && marke !== m.marke) { m.marke = marke; wird = 'neu'; }
    m.spanne = spanne;
    m.versatz = versatz;
    m.gang = (m.gang ?? 0) + 1;
  }
  m.kopf = kopf;
  return { spiel, versatz, hier, nr, wird };
}
/** Für ein Bild, das nur die Stelle von jetzt braucht und nichts mitschreibt. */
function nimmKopf(m, d, u) {
  const l = m.lauf;
  m.laeuft = Number.isFinite(d.tick);
  if (!l) return false;
  return m.laeuft ? rueckeVor(m, d, u, l.spanne, (spiel, nr) => markeVon(spiel, nr, l.spanne, 0, 0)).wird || true : haeltAn(m);
}
/** Ohne Lauf zeigt der Streifen wieder das erste Stück: Was man im Stand anspielt, klingt von vorn. */
function haeltAn(m) {
  if (m.fenster === undefined) return false;
  m.fenster = m.stueck = m.spanne = undefined;
  m.alt = m.neu = null;
  return 'neu';
}
/** Was in diesem Fenster gespielt wird, als Marke; leer ohne eigene Noten. `jeTakt`: Perioden eines LFO, der am Takt hängt. */
function markeVon(spiel, nr, spanne, versatz, jeTakt) {
  if (!spiel) return '';
  const von = nr * spanne, hier = spiel.noten.filter((n) => n.an >= von && n.an < von + spanne);
  if (!hier.length) return '';
  return `${Math.round(1000 * rest((von + versatz) * jeTakt / TAKT, 1)) % 1000} ${hier.map((n) => `${Math.round(n.an - von)}/${Math.round(n.aus - von)}/${n.ton}/${n.kraft}`).join(' ')}`;
}

/** Wie laut die Stimme an einer Stelle ist, in drei Stufen, und wie deckend ihre Linie dort steht. */
const stufe = (pegel) => (pegel > 0.35 ? 0 : pegel > 0.12 ? 1 : 2), DECKT = [1, 0.7, 0.4];
/** Eine gerechnete Linie über die Strecken `s`, `y` ihre Höhe je Stelle; wo die Stimme leiser wird, wird sie blasser. */
function linie(g, z, l, s, y, { farbe, a, dick, strich = null }) {
  g.lineWidth = dick;
  g.lineJoin = 'round';
  g.lineCap = 'butt';
  g.setLineDash(strich ?? []);
  const x = (i) => z.b * i / l.n;
  for (let k = 0; k < 3; k += 1) {
    let leer = true;
    g.beginPath();
    for (const [von, bis] of s) {
      for (let i = von, ab = true; i < bis; i += 1) {
        if (stufe(l.pegel[i]) !== k) { ab = true; continue; }
        if (ab) g.moveTo(x(i), y[i]);
        g.lineTo(x(i + 1), y[i + 1]);
        ab = leer = false;
      }
    }
    if (leer) continue;
    g.strokeStyle = rgba(farbe, a * DECKT[k]);
    g.stroke();
  }
  g.setLineDash([]);
}
/** Der Bereich eines LFO, dessen Phase nur die Engine kennt. */
function band(g, z, f, a, l, s, werte, weit) {
  if (!weit.some((v) => v > 0.01)) return;
  for (const [von, bis] of s) {
    g.beginPath();
    for (let i = von; i <= bis; i += 1) g.lineTo(z.b * i / l.n, hoehe(f, a, werte[i] + weit[i]));
    for (let i = bis; i >= von; i -= 1) g.lineTo(z.b * i / l.n, hoehe(f, a, werte[i] - weit[i]));
    g.closePath();
    g.fillStyle = rgba(z.f.licht, 0.16);
    g.fill();
    g.strokeStyle = rgba(z.f.licht, 0.5);
    g.lineWidth = 1;
    g.stroke();
  }
}
/** So genau kennt man den Zeitpunkt einer Messung (Sekunden). */
const BLOCK_S = 0.003;
/** Die gemessenen Linien durch die Punkte `p`, ab `links` (Ticks). Dazwischen folgen sie der Rechnung und legen den gemessenen Abstand
 *  dazu; kennt die den LFO nicht, laufen sie als glatte Kurve durch jeden Punkt.
 *  @returns {{ ecke: number, ton: number }} die Höhe beider Linien am letzten Punkt */
function weiss(g, z, f, a, l, p, deck, links = 0) {
  const x = (t) => z.b * t / l.spanne, y = (v) => hoehe(f, a, v), stelle = (t) => klemme(t / l.spanne * l.n, 0, l.n), rand = BLOCK_S * z.live.bpm * 16 / l.spanne * l.n;
  const spur = (feld, werte, weit, dick) => {
    let ende = NaN;
    const bei = (t) => { const i = stelle(t), j = Math.min(l.n - 1, Math.floor(i)); return werte[j] + (werte[j + 1] - werte[j]) * (i - j); };
    // In einem Anstieg, an einem Sprung zählt nur, was der Zeitpunkt nicht erklärt.
    const abstand = (v) => {
      let u = bei(v.t), o = u;
      for (let i = Math.max(0, Math.floor(stelle(v.t) - rand)), bis = Math.min(l.n, Math.ceil(stelle(v.t) + rand)); i <= bis; i += 1) { u = Math.min(u, werte[i]); o = Math.max(o, werte[i]); }
      return v[feld] - klemme(v[feld], u, o);
    };
    g.beginPath();
    // Je Ton ein Stück: Zwischen zweien reißt die Linie, wie der Klang.
    for (let von = 0; von < p.length;) {
      let bis = von + 1;
      while (bis < p.length && p[bis].an === p[von].an && p[bis].t > p[bis - 1].t && p[bis].t - p[bis - 1].t < 160) bis += 1;
      const q = p.slice(von, bis).filter((v) => Number.isFinite(v[feld]));
      von = bis;
      if (!q.length) continue;
      if (weit || q.some((v) => !Number.isFinite(bei(v.t)))) {
        g.moveTo(x(q[0].t), y(q[0][feld]));
        for (let i = 1; i < q.length; i += 1) {
          const [p0, p1, p2, p3] = [q[i - 2] ?? q[i - 1], q[i - 1], q[i], q[i + 1] ?? q[i]];
          g.bezierCurveTo(x(p1.t + (p2.t - p0.t) / 6), y(p1[feld] + (p2[feld] - p0[feld]) / 6), x(p2.t - (p3.t - p1.t) / 6), y(p2[feld] - (p3[feld] - p1[feld]) / 6), x(p2.t), y(p2[feld]));
        }
        ende = y(q[q.length - 1][feld]);
        continue;
      }
      // Der erste Wert kommt bis zu einem Bild nach dem Anschlag: Bis zu ihm trägt die Rechnung, ab ihrer ersten Stelle in diesem Ton.
      const erste = Math.min(Math.ceil(stelle(Math.max(links, q[0].t - Math.min(q[0].seit, 40)))), Math.floor(stelle(q[0].t)));
      let ab = Math.min(erste / l.n * l.spanne, q[0].t), d0 = abstand(q[0]);
      g.moveTo(x(ab), y(bei(ab) + d0));
      for (const v of q) {
        const d = abstand(v);
        for (let i = Math.floor(stelle(ab)) + 1; i < stelle(v.t); i += 1) g.lineTo(z.b * i / l.n, y(werte[i] + d0 + (d - d0) * (i / l.n * l.spanne - ab) / (v.t - ab)));
        ende = y(bei(v.t) + d);
        g.lineTo(x(v.t), ende);
        [ab, d0] = [v.t, d];
      }
    }
    g.lineWidth = dick;
    g.stroke();
    return ende;
  };
  if (!p.length) return { ecke: NaN, ton: NaN };
  g.lineJoin = 'round';
  g.lineCap = 'round';
  g.strokeStyle = rgba(z.f.mess, 0.8 * deck);
  const ton = spur('ton', l.ton, l.tonWeit[0] > 0, 1.25);
  g.strokeStyle = rgba(z.f.mess, deck);
  return { ton, ecke: spur('ecke', l.ecke, l.eckeWeit.some((v) => v > 0), 1.75) };
}

/** Ein Berg vom Boden des Streifens: `p` als `[x, Ausschlag 0 bis 1]`. */
function berg(g, z, f, p, { flaeche = 0, a = 0.4, farbe = z.f.mess } = {}) {
  const boden = f.y + f.h, y = (v) => boden - KICK_HOCH * f.h * klemme(1 + 20 * Math.log10(Math.max(1e-6, v)) / KICK_DB, 0, 1);
  g.beginPath();
  p.forEach(([x, v], i) => (i ? g.lineTo(x, y(v)) : g.moveTo(x, y(v))));
  g.strokeStyle = rgba(farbe, a);
  g.lineWidth = 1;
  g.lineJoin = 'round';
  g.stroke();
  if (!flaeche) return;
  g.lineTo(p[p.length - 1][0], boden);
  g.lineTo(p[0][0], boden);
  g.closePath();
  g.fillStyle = rgba(farbe, flaeche);
  g.fill();
}
/** Im Stand: wann die Kick kommt und wie lange sie klingt, aus ihren Reglern gerechnet (einmal je Kick, alle fünf Millisekunden). */
function kickRechnung(g, z, f, spiel, { von, spanne, bpm }) {
  const m = z.merke;
  if (amTakt(z) || !spiel.kick.length || !z.spiel?.kickWert) return;
  if (m.kickVon !== z.spiel) {
    const toene = schlagModell('kick', z.spiel.kickWert).toene, leise = 10 ** (-KICK_DB / 20);
    m.kickVon = z.spiel;
    m.kickForm = [];
    for (let i = 0, v = 1; toene.length && i <= 90 && v >= leise; i += 1) m.kickForm.push(v = Math.max(...toene.map((q) => Math.abs(q.h(i * 0.005)))));
  }
  for (const an of spiel.kick) {
    if (an < von || an >= von + spanne) continue;
    const p = m.kickForm.map((v, i) => [(an - von + i * 0.005 * bpm * 16) / spanne * z.b, v]).filter(([x]) => x <= z.b);
    if (p.length > 1) berg(g, z, f, p, { flaeche: 0.06, a: 0.2 });
  }
}

// ── Chor ────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Über so viele Dezibel wird eine Bahn dünner, bis sie endet. */
const BAHN_DB = 30;
/** So weit unter dem lautesten Ton des Akkords zählt ein Ton als still. */
const TON_STILL_DB = 36;
/** Das Spektrum fasst die letzten 85 Millisekunden zusammen; gemessen ist ihre Mitte. */
const MITTE_S = 0.043;
const BAND_DB = 96 / 255;
/** Ohne Noten singt das Bild denselben Akkord wie ein Griff im leeren Muster. */
const CHOR_BEISPIEL = Object.freeze({ noten: Object.freeze([45, 57, 60, 64, 69].map((ton) => Object.freeze({ an: 0, aus: 1.5 * TAKT, ton, kraft: 100 }))), laenge: 2 * TAKT, kick: Object.freeze([]) });
/** Diese Regler formen die Bahnen: Unter der Hand werden sie hell. */
const CHOR_FORM = ['amp.attackSeconds', 'amp.decaySeconds', 'amp.sustain', 'amp.releaseSeconds', 'pitch.transposeSemitones', 'glide.seconds', 'sample.velocity'];

/** Zwei Takte; stehen die Akkorde fast einen Takt oder länger, vier. Nie mehr als das Muster. */
export const chorSpanne = (s) => Math.min(Math.max(TAKT, s.laenge), (s.noten.some((n) => n.aus - n.an > 0.7 * TAKT) ? 4 : 2) * TAKT);

/**
 * Eine Note der Klangbank als Bahn (`probenspiel.rs`: Anstieg als S, Abfall und Ausklang um 60 dB in ihrer Zeit).
 * @param {(id: string) => number} w
 * @param {number} halt so lange liegt die Taste (s)
 * @param {number} [laut] ihr Anschlag in dB
 */
export function bahnVon(w, halt, laut = 0) {
  const a = Math.max(0.001, w('amp.attackSeconds')), d = w('amp.decaySeconds'), haelt = w('amp.sustain'), r = Math.max(0.01, w('amp.releaseSeconds'));
  const h = (t) => { const u = Math.min(1, t / a); return u < 1 ? u * u * (3 - 2 * u) : haelt + (1 - haelt) * abfall(t - a, d); };
  const pegel = (t) => 1 + (20 * Math.log10(Math.max(1e-6, h(t))) + laut) / BAHN_DB, p = [[0, 0]], bis = Math.min(a, halt);
  for (const u of [0.12, 0.25, 0.45, 0.7, 1]) p.push([u * bis, klemme(pegel(u * bis), 0, 1)]);
  // Hält der Ton nicht, fällt er am Anfang am schnellsten: Dort stehen die Stellen dichter.
  if (halt > a) for (let i = 1; i <= 8; i += 1) { const t = a + (halt - a) * (i / 8) ** 2; p.push([t, klemme(pegel(t), 0, 1)]); }
  const los = pegel(halt);
  if (los > 0) p.push([halt + los * BAHN_DB / 60 * r, 0]);
  return p;
}
/** Der Pegel einer Bahn nach `t` Sekunden. */
function pegelBei(p, t) {
  const i = p.findIndex(([s]) => s > t);
  if (i < 1) return i ? p[p.length - 1][1] : p[0][1];
  const [[t0, v0], [t1, v1]] = [p[i - 1], p[i]];
  return v0 + (v1 - v0) * (t - t0) / (t1 - t0);
}
/** Dieselbe Bahn bis `ende`: Dort schlägt derselbe Ton neu an. */
const gekappt = (p, ende) => (p[p.length - 1][0] > ende && ende > 0 ? [...p.filter(([t]) => t < ende), [ende, pegelBei(p, ende)]] : p);
/**
 * Welche Noten eine Stimme hintereinander singt. Ohne Gleiten jede nur ihre eigene; mit Gleiten geht jeder Ton, der noch gehalten wird,
 * zum nächstgelegenen des neuen Akkords, und was übrig bleibt, setzt neu an (`naechster_gleitender`). Noten, die binnen 24
 * Millisekunden kommen, sind ein Akkord.
 */
export function stimmenVon(noten, gleitet, jeS) {
  if (!gleitet) return noten.map((n) => [n]);
  const alle = [];
  let offen = [];
  for (let i = 0, bis = 0; i < noten.length; i = bis) {
    while (bis < noten.length && noten[bis].an - noten[i].an < 0.024 * jeS) bis += 1;
    const akkord = noten.slice(i, bis), paare = [], vergeben = new Set();
    offen = offen.filter((k) => k[k.length - 1].aus > noten[i].an);
    for (const k of offen) for (const n of akkord) { const v = k[k.length - 1]; if (v.aus > n.an) paare.push([Math.abs(v.ton - n.ton), k, n]); }
    for (const [, k, n] of paare.sort((p, q) => p[0] - q[0])) if (!vergeben.has(k) && !vergeben.has(n)) { vergeben.add(k).add(n); k.push(n); }
    for (const n of akkord) if (!vergeben.has(n)) { const k = [n]; alle.push(k); offen.push(k); }
  }
  return alle;
}
/** Wie laut es auf einer Tonhöhe klingt, in dBFS: das lauteste der drei Bänder um den Grundton. */
export function tonDb(spektrum, ton) {
  const n = spektrum.length, i = klemme(Math.floor(hzZuX(440 * 2 ** ((ton - 69) / 12)) * n), 1, n - 2);
  return Math.max(spektrum[i - 1], spektrum[i], spektrum[i + 1]) * BAND_DB - 96;
}
/** Legt ein Stück Bahn in den Pfad: `p` als `[x, Pegel, y]`, auch am leisesten Ende noch eine feine Linie. */
function legeBahn(g, p, dick) {
  const d = (q) => 0.4 + dick * q[1];
  g.moveTo(p[0][0], p[0][2] - d(p[0]));
  for (let i = 1; i < p.length; i += 1) g.lineTo(p[i][0], p[i][2] - d(p[i]));
  for (let i = p.length - 1; i >= 0; i -= 1) g.lineTo(p[i][0], p[i][2] + d(p[i]));
  g.closePath();
}
/** Die ersten sechs Teiltöne eines Tons in Halbtönen, und ob der Ausklang von `n` unter einem von `h` verschwindet. */
const TEILTOENE = [0, 12, 19, 24, 28, 31];
const verdeckt = (n, h) => TEILTOENE.some((k) => Math.abs(h.ton + k - n.ton) < 2.5);

/** Was die Regler aus den Noten eines Stücks machen: die Bahnen, solange die Taste liegt und danach, und worauf im Lauf zu hören ist. */
function bahnen(z, f, s, von, spanne) {
  const m = z.merke, jeS = z.live.bpm * 16, stimmung = z.wert('pitch.transposeSemitones') || 0, nachklang = z.wert('amp.releaseSeconds') * jeS;
  const staerke = new Map(s.noten.map((n) => [n.kraft, 0]));
  for (const v of staerke.keys()) staerke.set(v, 20 * Math.log10(anschlagLaut(z.wert, v / 127)));
  const laute = Math.max(...staerke.values()), laut = (n) => staerke.get(n.kraft) - laute;
  let u = Infinity, o = -Infinity;
  for (const n of s.noten) { u = Math.min(u, n.ton + stimmung); o = Math.max(o, n.ton + stimmung); }
  const luft = Math.max(1.5, (16 - (o - u)) / 2);
  [u, o] = [u - luft, o + luft];
  // Unter der Hand und im Lauf wächst der Ausschnitt nur: Dann wandern die Töne, nicht die Achse.
  if (m.achse && (z.zieht || z.geist || amTakt(z))) { u = Math.min(u, m.achse[0]); o = Math.max(o, m.achse[1]); }
  const { b } = z, y = (ton) => f.y + (o - ton) / (o - u) * f.h, dick = klemme(0.55 * f.h / (o - u), 0.8, 1.6);
  const haelt = new Path2D(), klingt = new Path2D(), strecken = [], bis = new Map(), wieder = new Map(), naechste = new Map();
  for (let i = s.noten.length - 1; i >= 0; i -= 1) { const n = s.noten[i]; wieder.set(n, naechste.get(n.ton) ?? Infinity); naechste.set(n.ton, n.an); }
  const gleiten = z.wert('glide.seconds') || 0, gleitS = Math.max(0.02, gleiten);
  for (const k of stimmenVon(s.noten, gleiten > 0, jeS)) {
    const erste = k[0], letzte = k[k.length - 1], halt = Math.max(0, letzte.aus - erste.an) / jeS, x = (t) => (erste.an - von + t * jeS) / spanne * b;
    if (erste.an >= von + spanne || letzte.aus + nachklang < von) continue;
    // Schlägt derselbe Ton noch einmal an, endet die Bahn kurz davor.
    let p = gekappt(bahnVon(z.wert, halt, laut(erste)), (wieder.get(letzte) - erste.an - 2 * spanne / b) / jeS);
    const ende = p[p.length - 1][0], wechsel = k.map((n) => (n.an - erste.an) / jeS);
    if (!(x(ende) > 0)) continue;
    // Ein gebundener Ton setzt nicht neu an: Die Bahn läuft weiter und biegt weich auf die neue Höhe.
    if (k.length > 1) p = [...p, ...wechsel.slice(1).flatMap((t) => [0, 0.2, 0.4, 0.6, 0.8, 1].map((q) => t + q * gleitS)).filter((t) => t < ende).map((t) => [t, pegelBei(p, t)])].sort((q, r) => q[0] - r[0]);
    const tonBei = (t) => { let i = k.length - 1; while (i > 0 && wechsel[i] > t) i -= 1; const q = i ? klemme((t - wechsel[i]) / gleitS, 0, 1) : 1; return k[i].ton + (i ? (k[i - 1].ton - k[i].ton) * (1 - q * q * (3 - 2 * q)) : 0); };
    const los = p.findIndex(([t]) => t > halt), q = p.map(([t, v]) => [x(t), v, y(tonBei(t) + stimmung)]);
    strecken.push(q);
    k.forEach((n, i) => bis.set(n, k[i + 1]?.an ?? erste.an + (ende + 0.2) * jeS));
    legeBahn(haelt, los < 0 ? q : q.slice(0, los), dick);
    if (los > 0) legeBahn(klingt, q.slice(los - 1), dick);
  }
  // Den Ausklang eines Tons hört man heraus, bis er verklungen ist oder ein anderer darüber anschlägt.
  for (const [n, ende] of bis) {
    let hoerbar = ende;
    for (const h of bis.keys()) if (h.aus > n.aus + 120 && h.an < hoerbar && verdeckt(n, h)) hoerbar = Math.min(hoerbar, Math.max(n.aus, h.an));
    bis.set(n, hoerbar);
  }
  return { achse: [u, o], haelt, klingt, strecken, lauf: { spanne, von, b, y, dick, stimmung, laut, bis } };
}

const chor = {
  raster(g, z, f) {
    const s = z.spiel?.noten.length ? z.spiel : CHOR_BEISPIEL, spanne = chorSpanne(s), schlaege = Math.round(spanne / SCHLAG);
    for (let i = 1; i <= schlaege; i += 1) { const x = z.b * i / schlaege; haar(g, x, f.y, x, f.y + f.h, i % 4 === 0 ? z.f.gitter : z.f.fein); }
    schrift(g, z, spanne === TAKT ? '1 Takt' : `${Math.round(spanne / TAKT)} Takte`, z.rechts, f.y + 8, 'right');
  },
  kurve(g, z, f) {
    const m = z.merke, s = z.spiel?.noten.length ? z.spiel : CHOR_BEISPIEL, spanne = chorSpanne(s), { nr } = fensterVon(z, spanne, s);
    const marke = [z.b, f.h, nr, spanne, z.live.bpm, z.wert('sample.dynamics'), ...CHOR_FORM.map(z.wert)].join(), steht = !z.geist && m.form?.marke === marke && m.form.s === s;
    const form = steht ? m.form : { ...bahnen(z, f, s, nr * spanne, spanne), marke, s }, { y, b } = form.lauf, [u, o] = form.achse;
    if (!z.geist) {
      if (z.zieht && !steht) { m.alt = m.neu = m.spitzen = null; m.hoch = -96; }
      [m.form, m.lauf, m.achse] = [form, form.lauf, form.achse];
      for (let c = 12 * Math.ceil(u / 12); c <= o; c += 12) { haar(g, 0, y(c), b, y(c), z.f.fein); if (y(c) > f.y + 18) schrift(g, z, `C${c / 12 - 1}`, z.rechts, y(c) + 3, 'right'); }
    }
    g.save();
    g.beginPath();
    g.rect(0, f.y, b, f.h);
    g.clip();
    if (z.geist) {
      g.beginPath();
      for (const q of form.strecken) q.forEach(([x, , hoch], i) => (i ? g.lineTo(x, hoch) : g.moveTo(x, hoch)));
      g.setLineDash([2, 3]);
      g.lineWidth = 1;
      g.strokeStyle = rgba(z.f.licht, 0.5);
      g.stroke();
    } else {
      // Was die Taste hält, steht kräftig; der Ausklang ist blasser.
      const farbe = beruehrt(z, ...CHOR_FORM) ? z.f.hell : z.f.licht;
      g.fillStyle = rgba(farbe, 0.9);
      g.fill(form.haelt);
      g.fillStyle = rgba(farbe, 0.5);
      g.fill(form.klingt);
    }
    g.restore();
  },
  mess() {},
  jetzt(g, z, f) {
    const m = z.merke, l = m.lauf, kopf = m.kopf;
    if (!l) return;
    g.beginPath();
    for (const [n, { p }] of m.neu ?? []) {
      const voll = Math.max(m.spitzen?.get(n.ton) ?? -96, (m.hoch ?? 0) - TON_STILL_DB), y = l.y(n.ton + l.stimmung);
      if (p.length > 1) legeBahn(g, p.map(([t, db]) => [l.b * t / l.spanne, klemme(1 + (db - voll) / BAHN_DB, 0, 1), y]), l.dick);
    }
    g.fillStyle = rgba(z.f.mess, 1);
    g.fill();
    if (Number.isFinite(kopf) && kopf <= l.spanne) haar(g, l.b * kopf / l.spanne, f.y, l.b * kopf / l.spanne, f.y + f.h, rgba(z.f.jetzt, 0.9));
  },
  /** Eine Messung der Spur: auf jeder klingenden Tonhöhe ihr Pegel. */
  nimm(m, d, u) {
    const l = m.lauf, jeS = u.bpm * 16, lauft = m.laeuft = Number.isFinite(d.tick);
    if (!l) return false;
    const o = lauft ? rueckeVor(m, d, u, l.spanne, (spiel, nr) => markeVon(spiel, nr, l.spanne, 0, 0)) : null, wird = o ? o.wird : haeltAn(m);
    let stelle;
    if (o) stelle = m.kopf + (Number.isFinite(d.innen?.tick) ? d.innen.tick - d.tick : 0) - MITTE_S * jeS;
    else {
      // Im Stand angesungen: über dem ersten Akkord des Bildes.
      if (wird || !d.da || !(d.innen?.seitS >= 0)) return wird;
      if (d.innen.seitS < (m.seit ?? Infinity)) m.alt = m.neu = null;
      m.seit = d.innen.seitS;
      const erste = (u.spiel?.noten.length ? u.spiel : CHOR_BEISPIEL).noten.find((n) => n.an >= l.von);
      if (!erste) return wird;
      m.kopf = erste.an - l.von + d.innen.seitS * jeS;
      stelle = m.kopf - MITTE_S * jeS;
    }
    const t = stelle + l.von, spalte = (x) => Math.floor(x / l.spanne * 246);
    if (d.da && stelle >= 0 && stelle <= l.spanne) {
      m.neu ??= new Map();
      m.spitzen ??= new Map();
      // Gehört wird auf die Töne dieses Stücks, vom Anschlag, bis sie nach ihren Reglern verklungen sind oder neu schlagen.
      for (const [n, bis] of l.bis) {
        if (n.an > t || t > bis) continue;
        const b = m.neu.get(n) ?? { p: [], weg: false }, davor = (b.p.length ? b : m.alt?.get(n) ?? m.alt?.get(n.gleich))?.p.at(-1);
        m.neu.set(n, b);
        // Losgelassen wird ein Ton nur noch leiser: Was dort wieder anschwillt, singt ein Nachbar.
        if (b.weg || (b.weg = t > n.aus && !davor)) continue;
        // Der erste Wert kommt bis zu ein Bild nach dem Anschlag: Dazwischen steigt der Ton.
        if (!b.p.length && t - n.an < 90) b.p.push([Math.max(0, n.an - l.von), -96]);
        const klingt = tonDb(d.spektrum, n.ton + l.stimmung), db = t > n.aus ? Math.min(klingt, davor[1]) : klingt;
        if (t <= n.aus) {
          m.hoch = Math.max(m.hoch ?? -96, db);
          // Wie laut diese Tonhöhe klingt, wenn sie voll klingt: Der Grundton einer tiefen Stimme ist von Natur aus leiser.
          m.spitzen.set(n.ton, Math.max(m.spitzen.get(n.ton) ?? -96, db - l.laut(n)));
        } else b.weg = db < Math.max(m.spitzen.get(n.ton) ?? -96, m.hoch - TON_STILL_DB) - BAHN_DB;
        if (b.p.length && spalte(b.p.at(-1)[0]) === spalte(stelle)) b.p.pop();
        b.p.push([stelle, db]);
      }
    }
    return wird || true;
  },
  // Quer gezogen klingen die Stimmen länger aus: Die Enden der Bahnen gehen mit der Hand.
  griffe: (z) => [{ kennung: 'ausklang', ids: ['amp.releaseSeconds'], flaeche: true, punkt: { x: z.b / 2, y: null },
    rechne: (s, dx) => [['amp.releaseSeconds', z.ausAnteil('amp.releaseSeconds', s.a[0] + dx / z.b)]] }],
};

/** Was ein Bild am Takt in einer eigenen Datei braucht (`geraet-bild-saeure.js`, `geraet-bild-spiel.js`). */
export const laufWerkzeug = Object.freeze({ A4, amTakt, ausschnitt, fensterVon, gemessen, hertzlinien, hoehen, koerper, linie, neben, nimmKopf, nimmLinien, rest, stellenVon, strecken });

bildAnmelden('federfilter', mitStreifen('filter', 0.38, feder));
bildAnmelden('chorfilter', mitStreifen('klangfilter', 0.4, chor));
