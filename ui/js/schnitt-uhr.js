/** Projektuhr wie TempoIndex: 960 PPQ, vier Viertel je Takt, BPM gelten ab ihrem Punkt. */
const PPQ = 960, SUB = 4294967296;
const karten = new WeakMap(), konstante = new Map();
function finde(a, wert, key) {
  let l = 0, r = a.length;
  while (l < r) { const m = (l + r) >>> 1; if (a[m][key] <= wert) l = m + 1; else r = m; }
  return a[Math.max(0, l - 1)];
}
export function schnittUhr(tempo = 120) {
  if (tempo?.sekundenAnTakt && tempo?.taktAnSekunde) return tempo;
  const karte = Array.isArray(tempo) ? tempo : tempo?.tempoKarte;
  const bpm = Number(typeof tempo === 'object' ? tempo?.tempo : tempo);
  if (!karte) {
    const b = Number.isFinite(bpm) && bpm > 0 ? bpm : 120;
    if (konstante.has(b)) return konstante.get(b);
    const u = { punkte: [{ takt: 0, sekunden: 0, bpm: b }], sekundenAnTakt: t => t * 240 / b, taktAnSekunde: s => s * b / 240 };
    if (konstante.size > 128) konstante.clear();
    konstante.set(b, u); return u;
  }
  // Die Karte ist Dokumentzustand. Bearbeitungen ersetzen die Liste; sie ändern niemals alte Undo-Stände.
  if (karten.has(karte)) return karten.get(karte);
  if (!Array.isArray(karte) || !karte.length) throw Error('Die Tempokarte braucht einen Beginn bei Tick 0.');
  let letzteEinheit = -1n, sekunden = 0;
  const punkte = karte.map((p, i) => {
    const at = p?.at, b = p?.bpm, sub = at?.subTick === undefined ? 0 : at.subTick;
    if (!Number.isSafeInteger(at?.tick) || at.tick < 0 || !Number.isInteger(sub) || sub < 0 || sub >= SUB || !Number.isFinite(b) || b < 1 || b > 1000) throw Error('Ungültige Position oder BPM in der Tempokarte.');
    const einheit = BigInt(at.tick) * BigInt(SUB) + BigInt(sub);
    if ((i === 0 && einheit !== 0n) || einheit <= letzteEinheit) throw Error('Tempopunkte müssen bei Tick 0 beginnen und streng steigen.');
    letzteEinheit = einheit;
    const takt = (at.tick + sub / SUB) / PPQ / 4;
    if (i) { const alt = karte[i - 1]; const vorher = (alt.at.tick + (alt.at.subTick === undefined ? 0 : alt.at.subTick) / SUB) / PPQ / 4; sekunden += (takt - vorher) * 240 / alt.bpm; }
    return { takt, sekunden, bpm: b };
  });
  const u = { punkte,
    // Negative Vollkontext-Ursprünge setzen das erste Tempo fort; sichtbare Clips bleiben im Projekt.
    sekundenAnTakt(t) { if (!Number.isFinite(t)) throw Error('Projektzeit ist nicht endlich.'); const p = finde(punkte, t, 'takt'); return p.sekunden + (t - p.takt) * 240 / p.bpm; },
    taktAnSekunde(s) { if (!Number.isFinite(s)) throw Error('Quellzeit ist nicht endlich.'); const p = finde(punkte, s, 'sekunden'); return p.takt + (s - p.sekunden) * p.bpm / 240; },
  };
  karten.set(karte, u); return u;
}
export const sekundenAnTakt = (takt, tempo) => schnittUhr(tempo).sekundenAnTakt(takt);
export const taktAnSekunde = (sekunden, tempo) => schnittUhr(tempo).taktAnSekunde(sekunden);
export const taktSpanneSekunden = (start, laenge, tempo) => sekundenAnTakt(start + laenge, tempo) - sekundenAnTakt(start, tempo);
export const sekundenSpanneTakte = (start, sekunden, tempo) => taktAnSekunde(sekundenAnTakt(start, tempo) + sekunden, tempo) - start;
