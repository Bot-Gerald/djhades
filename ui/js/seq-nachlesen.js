/**
 * Was jemand anders am offenen Stück schreibt, steht gleich im Bild: der Agent oder ein zweites Fenster.
 *
 * Gelesen wird sofort, wenn nichts in der Hand liegt, sonst, sobald sie frei ist. Hier steht nur, wann gelesen wird und was
 * danach dasteht; gelesen und gezeichnet wird im Editor (`seq-editor-projekt.js`).
 */

/** So beginnt der Name eines Schritts, den ein Agent getan hat (`AGENT` in `engine/src/projekt/bearbeitung/geteilt.rs`). */
export const AGENT = 'Agent: ';
/** So oft wird nachgesehen, ob die Hand frei ist, und so lange ist Pause zwischen zwei Lesungen. */
export const PAUSE_MS = 150;

/** `frei()`: Liegt nichts in der Hand, und läuft kein Auftrag? `lies()` holt den Stand und zeigt ihn. */
export function erstelleNachlesen({frei, lies, warte}) {
  let offen = false, laeuft = false, uhr = null;
  function spaeter() { if (uhr === null) uhr = warte(() => { uhr = null; versuche(); }, PAUSE_MS); }
  function versuche() {
    if (!offen || laeuft) return laeuft;
    if (!frei()) { spaeter(); return false; }
    offen = false; laeuft = true;
    // Scheitert es, liest der nächste Griff (`fremdGeschrieben` im Schreibweg); von selbst wiederholt sich nichts.
    Promise.resolve().then(lies).catch(() => {}).finally(() => { laeuft = false; if (offen) spaeter(); });
    return true;
  }
  return {
    /** Jemand anders hat geschrieben. `true`: Es wird gelesen, es ist nichts zu sagen. */
    melde() { offen = true; return versuche(); },
    offen: () => offen || laeuft,
  };
}

/** Der Satz nach dem Nachlesen. `davor` und `danach` sind der Verlauf dieses Fensters (`rueckgaengig`, `marke`, `markeVor`): Liegt
 * oben ein neuer Schritt des Agenten, nimmt ihn die eine Taste zurück, die er kennt. */
export function fremderSatz(davor, danach) {
  const von = satz => typeof satz === 'string' && satz.startsWith(AGENT);
  const alt = davor?.rueckgaengig ?? 0, neu = danach?.rueckgaengig ?? 0;
  if (von(danach?.marke) && (neu > alt || danach.marke !== davor?.marke) && neu >= alt) return `${danach.marke} · Strg + Z nimmt es zurück`;
  if (von(danach?.markeVor) && neu < alt) return `${AGENT}zurückgenommen – ${danach.markeVor.slice(AGENT.length)}`;
  return 'Von außen geändert';
}

/** So lange steht der Satz, sobald er ins Studio schaut, und so lange höchstens. Gefragt wird nach ihm in jedem Bild. */
const LESEZEIT_MS = 8000, LAENGSTENS_MS = 60000, VERBORGEN_MS = 1000;
/** Der Satz des Agenten im Meldeband. Wer mit ihm redet, schaut gerade woanders hin: Die Zeit zählt erst, wenn das Studio den Fokus
 * hat (`imBlick`) und zu sehen ist. Und er gilt nur, solange der Verlauf so dasteht: Nach dem nächsten eigenen Schritt nähme
 * Strg + Z den. */
export function erstelleAgentMeldung({jetzt, verlauf, imBlick}) {
  const lage = v => [v?.rueckgaengig, v?.wiederholen, v?.marke, v?.markeVor].join('|');
  let da = null;
  return {
    setze(satz) { const t = jetzt(); da = {satz, gefragt: t, bis: t + LESEZEIT_MS, ende: t + LAENGSTENS_MS, lage: lage(verlauf())}; },
    satz() {
      if (!da) return null;
      const t = jetzt();
      if (!imBlick() || t - da.gefragt > VERBORGEN_MS) da.bis = Math.min(t + LESEZEIT_MS, da.ende);
      da.gefragt = t;
      if (t > da.bis || lage(verlauf()) !== da.lage) da = null;
      return da?.satz ?? null;
    },
  };
}
