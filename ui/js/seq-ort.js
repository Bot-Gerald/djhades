/**
 * Wo man im Studio steht: die Positionszeile und die Takt-/Schrittrechnung.
 *
 * Muster, Takt und Schritt zählen ab 1 wie am Pult, der Tick ab 0. Ein Takt hat vier Viertel zu `ppq` Ticks und
 * sechzehn Schritte. Rein bis auf `erstelleOrt`, das nur Zuhörer benachrichtigt; kein DOM.
 */

const SCHRITTE_JE_TAKT = 16;

/** `{ takt, schritt }` ab 1 für einen Tick ab 0. Ein Tick vor dem Anfang zählt als Anfang. */
export function ortAus(tick, ppq = 960) {
  const t = Number.isFinite(tick) && tick > 0 ? tick : 0;
  const schrittTicks = ppq / 4;
  const schritt = Math.floor(t / schrittTicks + 1e-9);
  return {takt: Math.floor(schritt / SCHRITTE_JE_TAKT) + 1, schritt: schritt % SCHRITTE_JE_TAKT + 1};
}

/** Ohne Musterlänge steht nur „Takt 6“. */
export function ortText({musterNr, tick, laengeTicks, ppq = 960}) {
  const {takt, schritt} = ortAus(tick, ppq);
  const takte = Number.isFinite(laengeTicks) && laengeTicks > 0 ? Math.max(1, Math.ceil(laengeTicks / (4 * ppq) - 1e-9)) : null;
  const teile = [];
  if (Number.isInteger(musterNr) && musterNr > 0) teile.push(`Muster ${musterNr}`);
  teile.push(takte ? `Takt ${takt} von ${takte}` : `Takt ${takt}`);
  teile.push(`Schritt ${schritt} von ${SCHRITTE_JE_TAKT}`);
  teile.push(`Tick ${Math.max(0, Math.floor(Number.isFinite(tick) ? tick : 0))}`);
  return teile.join(' · ');
}

/**
 * Der Ort für Gerätefenster und Positionszeile: `aktuell()` und `abonniere(fn)`. `setze` meldet nur, wenn sich Muster, Schritt, Länge
 * oder Lauf ändern; ein Tick innerhalb desselben Schritts schreibt nichts. Klang je Muster: `spielt` sagt, ob die Zeitlinie dieses
 * Projekts läuft, `klingt` nennt das klingende Muster (null, wenn es nicht feststeht) — es kann ein anderes sein als das bearbeitete
 * (`musterId`), wenn eine Kette spielt.
 */
export function erstelleOrt() {
  let stand = {musterNr: null, musterId: null, tick: 0, laengeTicks: 0, laeuft: false, ppq: 960, spielt: false, klingt: null,
    klingtTick: null, seite: null, kreis: null, versatzMs: 0};
  let marke = '';
  const abos = new Set();
  return {
    aktuell: () => stand,
    abonniere(fn) { abos.add(fn); return () => abos.delete(fn); },
    setze(neu) {
      const n = {...stand, ...neu};
      const schritt = Math.floor((Number.isFinite(n.tick) ? Math.max(0, n.tick) : 0) / (n.ppq / 4) + 1e-9);
      const m = `${n.musterNr}|${n.musterId}|${schritt}|${n.laengeTicks}|${n.laeuft}|${n.ppq}|${n.spielt}|${n.klingt}|${n.seite}`;
      stand = n;
      if (m === marke) return false;
      marke = m;
      for (const fn of abos) { try { fn(stand); } catch { /* Ein Zuhörer hält die anderen nicht auf. */ } }
      return true;
    },
  };
}
