// Kick gegen Bass: Heben oder schlucken sich der Ausklang der Kick und die erste Bassnote danach?
//
// Gemessen, nicht gerechnet.
import { bahnenImMuster } from './geraet-musterklang.js';
import { liveBefehle } from './geraet-regler.js';
import { geraeteListe } from './seq-geraete-rack.js';
import { bpmVon, klangGruppe, mixVon, spurenVon, zustandVon } from './seq-mixer-modell.js';
import { schwungStelle, schwungVon } from './seq-schwung.js';
import { kickGrundton, schlagModell } from './trommel-modell.js';

/** Ticks je Takt auf der Planachse (960 je Viertel) und je Sekunde bei einem Schlag je Minute. */
const TAKT = 3840, TICKS_JE_BPM_S = 16;
/** Das Fenster nach dem Einsatz, in dem sich beide treffen, und was das Bild davor und danach zeigt. */
const FENSTER_S = 0.052, RAND_S = 0.02;
/** Raster der Rechnung je Sekunde, die Grenzen des Tiefbasses und die halbe Länge des Filters in Rasterschritten. Unter 30 Hz
 * liegt nur der Stoß, mit dem ein Bass anspringt; mitgezählt, stünde jedes Schlucken 1,2 dB zu milde da. */
const JE_S = 1920, BAND_HZ = [30, 130], HALB = 96;
/** Näher am Schlag trifft der Bass den Anschlag der Kick, später ist sie verklungen. */
const FRUEHESTENS_S = 0.02, SPAETESTENS_S = 0.4;
/** Leiser ist ein Bass nicht da; so viele Male wird gemittelt; so viel Vorrat an Klang bleibt liegen. */
const STILL = 10 ** (-60 / 20), MITTEL = 4, VORRAT_S = 0.6;
/** Die Tonfahrt der Kick, ihre Grenzen in Millisekunden und wie weit der Rat sucht. Weiter als eine Viertelschwingung darf sie nicht
 * vorlaufen. */
const TONFAHRT = 'vcokick.sweepMs', FAHRT = [5, 300], SUCHE = 10, VORLAUF = 0.25;

const tiefpass = hz => {
  const f = Float64Array.from({length: 2 * HALB + 1}, (_, i) => { const x = 2 * Math.PI * hz * (i - HALB) / JE_S; return (x ? Math.sin(x) / x : 1) * (0.5 + 0.5 * Math.cos(Math.PI * (i - HALB) / (HALB + 1))); });
  const summe = f.reduce((a, b) => a + b, 0); return f.map(w => w / summe);
};
const TIEFBASS = (() => { const [unten, oben] = BAND_HZ.map(tiefpass); return oben.map((w, i) => w - unten[i]); })();

// ── Wo zu messen ist ────────────────────────────────────────────────────────

/** Kick, Bass und die Nähte des bearbeiteten Musters: nach jedem Schlag die erste Bassnote, je Stelle im Takt einmal. `null`,
 * wenn eines davon fehlt oder gerade ein anderes Muster klingt. */
export function naehteVon(p, besitzer = 'global') {
  const z = zustandVon(p, besitzer), muster = (p?.patterns ?? []).find(m => m.id === z?.selectedPatternId), bpm = bpmVon(p, besitzer);
  if (!muster || !(bpm > 0) || z.chainEnabled || (z.playingPatternId ?? muster.id) !== muster.id) return null;
  const spuren = spurenVon(p, besitzer), istKick = s => /kick$/i.test(s.content.instrument.name) || /^kick/i.test(s.name ?? '');
  // Pumpen kann auch auf der Clap oder dem Grollen liegen; gemessen wird trotzdem die Kick, sobald eine zu erkennen ist.
  const quelle = spuren.find(s => s.id === mixVon(p, besitzer).duckQuelle), kick = quelle && istKick(quelle) ? quelle : spuren.find(istKick) ?? quelle; if (!kick) return null;
  const schwung = schwungVon(muster), je = 960 / (p.ppq || 960), nachSpur = new Map();
  for (const n of muster.notes ?? []) { if (!nachSpur.has(n.trackId)) nachSpur.set(n.trackId, []); nachSpur.get(n.trackId).push(n); }
  const noten = s => (nachSpur.get(s.id) ?? []).map(n => ({tick: schwungStelle((n.start?.tick ?? 0) * je, schwung, schwung.tracks?.[s.id] ?? 1), note: n.pitch})).sort((a, b) => a.tick - b.tick);
  // Mehrere Bässe: Der tiefste trifft die Kick.
  const mitte = l => l.reduce((a, n) => a + n.note, 0) / l.length;
  const bass = spuren.filter(s => s !== kick && klangGruppe(s) === 'bass').map(s => ({s, linie: noten(s)})).filter(b => b.linie.length).sort((a, b) => mitte(a.linie) - mitte(b.linie))[0]; if (!bass) return null;
  const schlaege = noten(kick), stellen = new Map(), jeS = TICKS_JE_BPM_S * bpm; let i = 0;
  schlaege.forEach((schlag, nr) => {
    while (i < bass.linie.length && bass.linie[i].tick <= schlag.tick) i++;
    const erste = bass.linie[i], s = erste && (erste.tick - schlag.tick) / jeS; if (!erste || erste.tick >= (schlaege[nr + 1]?.tick ?? Infinity) || s < FRUEHESTENS_S || s > SPAETESTENS_S) return;
    const stelle = Math.round(erste.tick % TAKT); if (!stellen.has(stelle)) stellen.set(stelle, {stelle, s, kickNote: schlag.note, bassNote: erste.note});
  });
  if (!stellen.size) return null;
  // Der Klang je Muster liegt über dem Grundklang der Spur, wie in der Engine.
  const eigen = Object.values(p.extensions?.musterKlang?.muster?.[muster.id]?.geraete ?? {}).map(g => g?.spuren?.[kick.id]?.werte).find(Boolean);
  return {bpm, kick: {id: kick.id, nr: spuren.indexOf(kick)}, bass: {id: bass.s.id, nr: spuren.indexOf(bass.s)}, werte: kick.content.instrument.name === 'vcokick' ? {...kick.content.instrument.parameters, ...eigen} : null, naehte: [...stellen.values()]};
}

// ── Messen ──────────────────────────────────────────────────────────────────

/** Eine Spur als Schwingung auf der Planachse, in Sekunden. */
function spurwelle() {
  let zeit = [], wert = [], ende = -Infinity;
  const leere = () => { zeit = []; wert = []; ende = -Infinity; };
  return {
    leere,
    nimm(bild) {
      const dauer = bild.huelleS, f = bild.huelleFein; if (!(dauer > 0) || !Number.isFinite(bild.tick) || !(bild.bpm > 0) || !f) return;
      const bis = bild.tick / (TICKS_JE_BPM_S * bild.bpm), n = f.length / 2;
      // Eine Lücke oder ein Sprung im Plan.
      if (Math.abs(bis - dauer - ende) > 0.004) leere();
      for (let j = 0; j < n; j++) { zeit.push(bis - dauer * (1 - (j + 0.5) / n)); wert.push((f[2 * j] + f[2 * j + 1]) / 2); }
      ende = bis; let weg = 0; while (weg < zeit.length && zeit[weg] < bis - VORRAT_S) weg++; if (weg) { zeit.splice(0, weg); wert.splice(0, weg); }
    },
    von: () => zeit[0] ?? Infinity, bis: () => ende,
    /** `zahl` Werte des Tiefbasses ab `von`, im festen Raster. */
    tief(von, zahl) {
      const roh = new Float64Array(zahl + 2 * HALB); let k = 0;
      for (let i = 0; i < roh.length; i++) { const t = von + (i - HALB) / JE_S; while (k < zeit.length - 2 && zeit[k + 1] < t) k++; const a = (t - zeit[k]) / (zeit[k + 1] - zeit[k]); roh[i] = wert[k] + (wert[k + 1] - wert[k]) * Math.min(1, Math.max(0, a)); }
      return Float64Array.from({length: zahl}, (_, i) => { let s = 0; for (let j = 0; j < TIEFBASS.length; j++) s += roh[i + j] * TIEFBASS[j]; return s; });
    },
  };
}
/** Was sich ab `ab` trifft: die Leistungen beider, ihr gemeinsamer Teil (`kb`) und der mit der Kick eine Viertelschwingung
 * später (`qb`). Aus den beiden lässt sich jede Drehung der Kick ablesen. */
function treffen(k, b, ab, zahl, hz) {
  let kk = 0, bb = 0, kb = 0, qb = 0; const viertel = Math.min(ab, JE_S / (4 * hz)), ganz = Math.floor(viertel), rest = viertel - ganz;
  for (let i = ab; i < ab + zahl; i++) { const q = k[i - ganz] * (1 - rest) + (k[i - ganz - 1] ?? k[i - ganz]) * rest; kk += k[i] ** 2; bb += b[i] ** 2; kb += k[i] * b[i]; qb += q * b[i]; }
  return {kk: kk / zahl, bb: bb / zahl, kb: kb / zahl, qb: qb / zahl};
}
const dezibel = x => 10 * Math.log10(Math.max(1e-3, x));

/** Hört Kick und Bass zu und nennt je Naht, was der Tiefbass gewinnt oder verliert: die Leistung der Summe gegen die Summe
 * der Leistungen, im Mittel der letzten vier Male. */
export function erstelleNahtMessung() {
  const wellen = {kick: spurwelle(), bass: spurwelle()}; let plan = null, treffer = new Map(), gehoert = new Set();
  return {
    plane(neu) { plan = neu; treffer = new Map(); gehoert = new Set(); wellen.kick.leere(); wellen.bass.leere(); },
    nimm(wer, bild) { wellen[wer].nimm(bild); },
    /** Zurück kommt die schlechteste Naht oder `null`, wenn nichts neu ist. */
    lies() {
      if (!plan) return null;
      const {kick, bass} = wellen, von = Math.max(kick.von(), bass.von()) + HALB / JE_S, bis = Math.min(kick.bis(), bass.bis()) - HALB / JE_S, takt = TAKT / (TICKS_JE_BPM_S * plan.bpm); if (!(bis > von)) return null;
      let neu = false; const rand = Math.round(RAND_S * JE_S), fenster = Math.round(FENSTER_S * JE_S);
      for (const n of plan.naehte) {
        const p = n.stelle / (TICKS_JE_BPM_S * plan.bpm), t = p + Math.floor((bis - RAND_S - FENSTER_S - p) / takt) * takt, alt = treffer.get(n.stelle);
        if (t - RAND_S < von || (alt && t < alt.t + 0.001)) continue;
        const k = kick.tief(t - RAND_S, fenster + 2 * rand), b = bass.tief(t - RAND_S, fenster + 2 * rand);
        const mal = treffen(k, b, rand, fenster, 440 * 2 ** ((n.bassNote - 69) / 12)); gehoert.add(n.stelle); if (Math.sqrt(mal.bb) < STILL) continue;
        treffer.set(n.stelle, {t, male: [...(alt?.male ?? []), mal].slice(-MITTEL), kick: k, bass: b, naht: n}); neu = true;
      }
      if (!neu) return null;
      const alle = [...treffer.values()].map(({male, kick: k, bass: b, naht: n}) => {
        const m = {}; for (const f of ['kk', 'bb', 'kb', 'qb']) m[f] = male.reduce((a, x) => a + x[f], 0) / male.length;
        return {...n, ...m, db: dezibel(1 + 2 * m.kb / (m.kk + m.bb)), kickDb: dezibel(m.kk), bassDb: dezibel(m.bb), kurven: {kick: k, bass: b, einsatz: rand / (fenster + 2 * rand)}};
      });
      return {...alle.reduce((a, b) => b.db < a.db ? b : a), alle: gehoert.size === plan.naehte.length ? alle : null};
    },
  };
}

// ── Raten ───────────────────────────────────────────────────────────────────

const gemerkt = new WeakMap();
/** `lageDerKick`, je Klang der Kick nur einmal gerechnet. */
function lage(werte, ms, note, s) {
  if (!gemerkt.has(werte)) gemerkt.set(werte, new Map());
  const da = gemerkt.get(werte), schluessel = `${ms} ${note} ${s}`; if (!da.has(schluessel)) da.set(schluessel, lageDerKick(werte, ms, note, s));
  return da.get(schluessel);
}
/** Wo in ihrer Schwingung die Kick `s` Sekunden nach dem Anschlag steht; `null`, solange ihre Tonfahrt dort noch läuft. */
export function lageDerKick(werte, ms, note, s) {
  const grund = kickGrundton(note, werte['vcokick.tuneHz'] ?? 49, werte['vcokick.followNote'] ?? 0);
  const {hz} = schlagModell('kick', id => id === TONFAHRT ? ms : id === 'vcokick.followNote' ? 0 : id === 'vcokick.tuneHz' ? grund : werte[id]).ton;
  const laufe = (von, bis) => { const n = Math.ceil((bis - von) * 3000), dt = (bis - von) / n; let u = 0; for (let i = 0; i < n; i++) u += hz(von + (i + 0.5) * dt) * dt; return u; };
  return laufe(s, s + FENSTER_S) - grund * FENSTER_S < VORLAUF ? laufe(0, s) : null;
}
/**
 * Die nächste Tonfahrt, mit der sich beide so gut heben wie mit der besten, und was sie bringt; `null`, wenn es kein ganzes
 * Dezibel zu holen gibt oder die Kick keine Tonfahrt hat. Es zählt immer die schlechteste Naht: Eine Tonfahrt, die eine hebt und
 * dafür eine andere schluckt, ist kein Rat, und solange nicht jede gemessen ist, gibt es keinen.
 */
export function ratZur(plan, n) {
  if (!plan?.werte || !n.alle) return null;
  const fahrt = plan.werte[TONFAHRT] ?? 18, heute = n.alle.map(x => lage(plan.werte, fahrt, x.kickNote, x.s)); if (heute.includes(null)) return null;
  const mit = (x, da, davor) => { const w = 2 * Math.PI * (da - davor); return dezibel(1 + 2 * (x.kb * Math.cos(w) - x.qb * Math.sin(w)) / (x.kk + x.bb)); };
  const schritt = fahrt < 30 ? 1 : 2, wahl = [];
  for (let i = -SUCHE; i <= SUCHE; i++) {
    const ms = Math.round(fahrt) + i * schritt, da = ms < FAHRT[0] || ms > FAHRT[1] ? [null] : n.alle.map(x => lage(plan.werte, ms, x.kickNote, x.s));
    if (!da.includes(null)) wahl.push({ms, db: Math.min(...n.alle.map((x, j) => mit(x, da[j], heute[j])))});
  }
  const best = Math.max(n.db, ...wahl.map(w => w.db)); if (best - n.db < 1) return null;
  const r = wahl.filter(w => w.db >= best - 0.3).reduce((a, b) => Math.abs(b.ms - fahrt) < Math.abs(a.ms - fahrt) ? b : a);
  return {...r, fahrt};
}
/**
 * Was ein Klick auf den Rat tut: `befehle` sofort, `rumpf` als eine Tat, also ein Schritt zurück. Führt im Muster eine Fahrt die
 * Tonfahrt, geht sie mit aus; sonst nähme sie den Wert gleich wieder fort. `null`, wenn die Kick in keinem Gerät liegt.
 */
export function ratGriff(p, kick, ms, muster = null) {
  const geraet = geraeteListe(p).find(g => (g.rollen ?? []).some(r => r.spur === kick)); if (!geraet) return null;
  const {rolle} = geraet.rollen.find(r => r.spur === kick), aus = bahnenImMuster(p, [kick], TONFAHRT, muster);
  return {geraet, befehle: liveBefehle(p, [kick], TONFAHRT, ms),
    rumpf: {tat: 'geraetWerte', geraet: geraet.id, werte: {[rolle]: {[TONFAHRT]: ms}}, ...(aus.length ? {fahrtenAus: aus} : {})}};
}
