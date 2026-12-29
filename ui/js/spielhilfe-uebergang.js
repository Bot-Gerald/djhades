// Übergänge setzen, Dauer in Takten, Fahrt umkehren: die Rechnung hinter der Front des Übergangsgeräts. Rein, ohne Seite.
import { neueNote, tickVon } from './geraet-noten.js';

export const TAKT_TICKS = 3840;
export const DAUERN = Object.freeze([0.5, 1, 2, 4, 8, 16]);
export const LAENGEN = Object.freeze([1, 2, 4, 8]);
/** Grenzen von `styx.timeSeconds` im Katalog. */
export const DAUER_MIN_S = 0.05, DAUER_MAX_S = 60;
/** Rollen, deren Dauer eine Fahrt ist (beim Einschlag ist sie die Abklingzeit der Rauschfahne). */
export const FAHRTROLLEN = Object.freeze(['riser', 'down', 'sweep', 'tonriser']);
/** Rollen des Dialogs: Note und ob sie zum Ziel hinführt (`vor`) oder dort beginnt (`ab`). */
export const UEBERGANG_ROLLEN = Object.freeze({
  riser: { ton: 60, lage: 'vor', modus: 'gate' },
  tonriser: { ton: 67, lage: 'vor', modus: 'gate' },
  impact: { ton: 33, lage: 'ab', modus: 'oneShot' },
  down: { ton: 60, lage: 'ab', modus: 'gate' },
});
export const UEBERGANG_VORGABE = Object.freeze(['riser', 'impact']);
const SCHLAG_TICKS = 960;
const PAARE = Object.freeze([['filter.startHz', 'filter.endHz'], ['amp.startDb', 'amp.endDb'], ['mod.rateStartHz', 'mod.rateEndHz']]);

/** Die Dauer in Takten je Stufe von `styx.timeBars` (0: aus, es gelten die Sekunden) und die Pulse je Takt je Stufe von
 *  `mod.divStart` und `mod.divEnd`; dieselben Zahlen stehen in `styx.rs`. */
export const DAUER_STUFEN = Object.freeze([0, 0.5, 1, 2, 4, 8, 16, 32]);
export const PULS_STUFEN = Object.freeze([0, 1, 2, 4, 8, 12, 16, 24, 32]);
/** Die Stufe, deren Dauer `takte` am nächsten liegt (im Verhältnis gemessen). */
export const naechsteStufe = (takte) => DAUER_STUFEN.reduce((best, n, i) => (i && Math.abs(Math.log2(n / takte)) < Math.abs(Math.log2(DAUER_STUFEN[best] / takte)) ? i : best), 1);
/** Eine Dauer als Regler: im Takt, wenn eine Stufe sie auf 1 % trifft, sonst in Sekunden. */
export function dauerWerte(sekunden, bpm) {
  const takte = sekunden * bpm / 240, i = naechsteStufe(takte);
  return { 'styx.timeBars': Math.abs(takte / DAUER_STUFEN[i] - 1) <= 0.01 ? i : 0, 'styx.timeSeconds': sekunden };
}

export const sekundenFuer = (takte, bpm) => takte * 240 / bpm;
export const taktName = (n) => (n === 0.5 ? '½' : String(n));
const taktWort = (n) => `${taktName(n)} ${n <= 1 ? 'Takt' : 'Takte'}`;

/** Die Dauer-Tasten beim Tempo `bpm`; `aktiv` ist die, deren Zeit die eingestellte auf 1 % trifft. */
export function dauerTasten(bpm, sekunden) {
  return DAUERN.map((takte) => {
    const s = sekundenFuer(takte, bpm), passt = s >= DAUER_MIN_S && s <= DAUER_MAX_S;
    return { takte, name: taktName(takte), sekunden: s, aktiv: passt && Math.abs(sekunden - s) <= 0.01 * s,
      gesperrt: passt ? null : `${taktWort(takte)} bei ${Math.round(bpm)} BPM sind ${Math.round(s)} s, das Gerät kann ${DAUER_MAX_S} s` };
  });
}

export function dauerAnpassen(sekunden, bpmVorher, bpm) {
  if (!(bpmVorher > 0) || bpmVorher === bpm) return null;
  const alt = dauerTasten(bpmVorher, sekunden).find((t) => t.aktiv);
  if (!alt || dauerTasten(bpm, sekunden).some((t) => t.aktiv)) return null;
  const s = sekundenFuer(alt.takte, bpm);
  if (s < DAUER_MIN_S || s > DAUER_MAX_S) return null;
  const zahl = (b) => String(Math.round(b * 10) / 10).replace('.', ',');
  return { takte: alt.takte, sekunden: s, satz: `${taktWort(alt.takte)} bei ${zahl(bpmVorher)}, jetzt ${zahl(bpm)}` };
}

/**
 * Setzt einen Übergang auf eine Taktlinie. Was hinführt, endet dort; was dort einschlägt, beginnt dort. Liegt das Ziel am
 * Musterende, steht der Einschlag auf Tick 0.
 * @param {{ noten: object[], laengeTicks: number, spuren: Record<string,string|null>, rollen: string[], zielTakt: number,
 * takte: number, bpm: number, kennung: () => string }} w  `zielTakt`: 1 = Ende des ersten Takts.
 * @returns {{ gesperrt: string } | { weg: string[], setzen: object[], werte: object, hinweis: string }}
 */
export function setzeUebergang(w) {
  const rollen = (w.rollen ?? []).filter((r) => UEBERGANG_ROLLEN[r] && w.spuren?.[r]);
  if (!rollen.length) return { gesperrt: 'Keine Rolle gewählt' };
  const L = w.laengeTicks, ziel = Math.min(L, Math.round(w.zielTakt * TAKT_TICKS));
  if (!(ziel > 0)) return { gesperrt: 'Das Ziel liegt vor dem ersten Takt' };
  const wunsch = w.takte * TAKT_TICKS, sekunden = (ticks) => sekundenFuer(ticks / TAKT_TICKS, w.bpm);
  const amEnde = ziel >= L, ab = amEnde ? 0 : ziel, weg = new Set(), setzen = [], werte = {}, saetze = [];
  for (const rolle of rollen) {
    const r = UEBERGANG_ROLLEN[rolle], vor = r.lage === 'vor';
    const start = vor ? Math.max(0, ziel - wunsch) : ab;
    const ende = vor ? ziel : rolle === 'impact' ? Math.min(L, ab + SCHLAG_TICKS) : Math.min(L, ab + wunsch);
    if (rolle !== 'impact') {
      const s = sekunden(ende - start);
      if (s > DAUER_MAX_S) return { gesperrt: `${taktWort((ende - start) / TAKT_TICKS)} sind länger als ${DAUER_MAX_S} s` };
      werte[rolle] = { 'styx.timeSeconds': Math.max(DAUER_MIN_S, s) };
    }
    for (const n of w.noten ?? []) {
      if (n.trackId !== w.spuren[rolle]) continue;
      const a = tickVon(n.start), e = a + tickVon(n.duration);
      if (a < ende && e > start) weg.add(n.id);
    }
    setzen.push(neueNote({ id: w.kennung(), trackId: w.spuren[rolle], startTick: start, dauerTicks: ende - start, pitch: r.ton,
      velocity: 112, mode: r.modus }));
  }
  if (rollen.some((r) => UEBERGANG_ROLLEN[r].lage === 'vor') && ziel < wunsch) saetze.push('Der Anlauf beginnt am Musteranfang und ist kürzer');
  if (amEnde && rollen.some((r) => UEBERGANG_ROLLEN[r].lage === 'ab')) saetze.push('Der Einschlag klingt beim nächsten Durchlauf');
  return { weg: [...weg], setzen, werte, hinweis: saetze.join('. ') };
}

/** Tauscht Start und Ende der Fahrt: Filter, Pegel, Pulsrate; nur Paare, die die Tafel kennt, in ihren Grenzen. */
export function umkehren(tafel, wert) {
  const p = (id) => (tafel ?? []).find((x) => x.id === id), werte = {};
  const passe = (q, x) => Math.min(q.max ?? Infinity, Math.max(q.min ?? -Infinity, x));
  for (const [a, b] of PAARE) {
    const pa = p(a), pb = p(b);
    if (!pa || !pb || wert(a) === wert(b)) continue;
    werte[a] = passe(pa, wert(b)); werte[b] = passe(pb, wert(a));
  }
  return Object.keys(werte).length ? { werte } : { gesperrt: 'Start und Ende sind gleich' };
}
