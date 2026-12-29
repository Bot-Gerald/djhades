// Der Vorschlag klingt mit, bevor er geschrieben ist: Noten gehen als einzelne Anschläge auf die Spur, im Takt des laufenden Musters.
// Geplant wird kurz voraus aus der gehörten Stelle plus Ausgabelatenz; jede Note bekommt ihr Ende, auch wenn der Vorschlag wechselt,
// der Beat hält oder der Reiter verschwindet.
import { neueId, seqNoteAn, seqNoteAus } from './protocol.js';

const VORAUS_MS = 48;
/** Ab einer Viertel liegt ein Ton; kürzere holt beim Einstieg niemand nach. Ein Rest unter 80 ms wäre nur ein Klick. */
const LIEGT = 960, REST_MS = 80;
/** Wer genau auf einem Ton einsteigt, hört ihn: Zwischen dem Klick und dem ersten Blick auf die Uhr vergeht ein Hauch. */
const HAUCH_MS = 3;
let laufnummer = 0;
/** Eigene Nummern je Anschlag, weit weg von denen der Klaviatur und im Bereich der Engine (`instanz` ist dort 16 Bit). */
const naechste = () => 50000 + (laufnummer = (laufnummer + 1) % 10000);

/** @param {(befehl: object) => unknown} sende
   @param {{ latenzMs?: () => number, uhr?: () => number }} [o] */
export function erstelleHoerer(sende, { latenzMs = () => 30, uhr = () => performance.now() } = {}) {
  /** Anschläge, die klingen oder warten: Nummer → `{ art, zeit, ... }`. */
  const offen = new Map();
  let plan = null, letzterTick = null, bis = null, einstieg = false;

  /** `silbe`: welches Wort Kokytos auf diesem Ton singt; ohne sie entscheidet das Gerät. */
  function an({ adresse, ton, staerke, dauerMs, inMs = 0, liegt = false, silbe = 0 }) {
    const nr = naechste(), e = { ton, adresse, klingt: false, warte: 0, ende: 0, liegt };
    offen.set(nr, e);
    const los = () => {
      const b = seqNoteAn(neueId(), adresse.stimme, ton, Math.max(1, Math.min(127, Math.round(staerke))), nr, adresse.seqDeck, silbe);
      if (!b || sende(b) === false) { offen.delete(nr); return; }
      e.klingt = true;
      e.ende = setTimeout(() => aus(nr), Math.max(20, dauerMs));
    };
    if (inMs > 1) e.warte = setTimeout(los, inMs); else los();
    return nr;
  }
  function aus(nr) {
    const e = offen.get(nr); if (!e) return;
    clearTimeout(e.warte); clearTimeout(e.ende); offen.delete(nr);
    if (e.klingt) { const b = seqNoteAus(neueId(), e.adresse.stimme, e.ton, nr, e.adresse.seqDeck); if (b) sende(b); }
  }
  function still() { for (const nr of [...offen.keys()]) aus(nr); letzterTick = null; bis = null; }
  /** Der Plan ist neu, oder der Lauf beginnt mitten darin: Lange Töne wechseln jetzt. Was in beiden liegt, klingt durch. */
  function steigeEin(ort, jeMs) {
    const L = plan.laenge, hier = ((ort % L) + L) % L, schon = hier + Math.min(0, bis - ort), soll = new Map();
    for (const n of plan.noten) {
      if (n.dauer < LIEGT) continue;
      const rest = (n.start + n.dauer - hier) / jeMs, gleich = (((n.start - hier) % L) + L) % L < bis - ort;
      if (gleich || (n.start < schon && rest > REST_MS)) soll.set(n.ton, { n, rest: gleich ? n.dauer / jeMs : rest });
    }
    for (const [nr, e] of [...offen]) {
      if (!e.liegt) continue;
      const x = e.klingt && e.adresse.stimme === plan.adresse.stimme && e.adresse.seqDeck === plan.adresse.seqDeck ? soll.get(e.ton) : null;
      if (!x) { aus(nr); continue; }
      soll.delete(e.ton); clearTimeout(e.ende); e.ende = setTimeout(() => aus(nr), x.rest);
    }
    for (const { n, rest } of soll.values()) an({ adresse: plan.adresse, ton: n.ton, staerke: n.staerke, dauerMs: rest, liegt: true, silbe: n.silbe });
  }

  return {
    /** Ein Akkord oder Ton sofort, für die Hand auf einer Kachel. */
    spiele(adresse, toene, { staerke = 96, dauerMs = 420, silbe = 0 } = {}) { for (const ton of toene) an({ adresse, ton, staerke, dauerMs, silbe }); },
    /** Der Plan: `{ adresse, noten: [{ start, dauer, ton, staerke, silbe }], laenge }` in Ticks des Musters, oder null. */
    setze(p) { plan = p?.noten?.length ? { ...p, noten: [...p.noten].sort((a, b) => a.start - b.start) } : null; if (!plan) still(); else einstieg = true; },
    /** Je Bild: `tick` ist die gehörte Stelle im Muster, `null` im Stand. */
    bild(tick, bpm) {
      if (!plan || tick === null || !Number.isFinite(tick) || !(bpm > 0)) { if (letzterTick !== null) still(); return; }
      const jeMs = bpm * 960 / 60000, L = plan.laenge;
      const ort = tick + Math.max(0, latenzMs()) * jeMs, ziel = ort + VORAUS_MS * jeMs;
      const weg = letzterTick === null ? L : (((tick - letzterTick) % L) + L) % L;
      // Sprung oder Beginn: von hier an neu planen; nachgeholt wird nur, was noch liegt.
      if (bis === null || weg > 500 * jeMs) { bis = ort - HAUCH_MS * jeMs; einstieg = true; } else bis -= letzterTick + weg - tick;
      letzterTick = tick;
      if (einstieg) { einstieg = false; steigeEin(ort, jeMs); }
      if (ziel <= bis) return;
      for (let runde = Math.floor(bis / L); runde <= Math.floor(ziel / L); runde++) for (const n of plan.noten) {
        const t = n.start + runde * L;
        if (t < bis) continue;
        if (t >= ziel) break;
        an({ adresse: plan.adresse, ton: n.ton, staerke: n.staerke, dauerMs: n.dauer / jeMs, inMs: (t - ort) / jeMs, liegt: n.dauer >= LIEGT, silbe: n.silbe });
      }
      bis = ziel;
    },
    still,
    /** Töne, die gerade klingen. */
    toene: () => [...offen.values()].filter((e) => e.klingt).map((e) => e.ton),
    zahl: () => offen.size,
    uhr,
  };
}
