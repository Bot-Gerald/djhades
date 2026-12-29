// Ein gebautes Stück hören, bevor es geschrieben ist.
//
// Die Engine plant es aus der Datei und dem, was hier anders ist (`vorschauVon`).
import { bpmVon } from './muster-tempo.js';
import { seqBesitzer } from './seq-projekt.js';

/**
 * Was an `neu` anders ist als an `alt`, in der Form des Felds `stueck` von `seqZeitlinieAktivieren`. Verglichen wird, ob es noch dasselbe
 * Objekt ist: Ein Stand wird nie verändert, nur ersetzt.
 */
export function vorschauVon(alt, neu, marke, adresse = 'global') {
  const da = new Set([...alt.patterns, ...(alt.automation ?? [])]), muster = neu.patterns.filter((m) => !da.has(m)), klang = (p, id) => p.extensions?.musterKlang?.muster?.[id];
  const klaenge = muster.filter((m) => klang(alt, m.id) || klang(neu, m.id)).map((m) => [m.id, klang(neu, m.id) ?? null]);
  return { marke, muster, bahnen: (neu.automation ?? []).filter((b) => !da.has(b)), ...(klaenge.length ? { klang: Object.fromEntries(klaenge) } : {}), kette: seqBesitzer(neu, adresse).zustand.chain };
}

/** Was die Live-Anzeige von einem Stand braucht: Tempo, Länge je Muster und die Folge der Kette. */
export function anzeigeVon(projekt, adresse = 'global') {
  const { zustand, muster } = seqBesitzer(projekt, adresse), laengen = new Map(muster.map((m) => [m.id, m.length.tick + (m.length.subTick ?? 0) / 4294967296]));
  return { bpm: zustand.tempoBpm, tempi: new Map(muster.map((m) => [m.id, bpmVon(projekt, adresse, m.id)])), laengen, kette: zustand.chain.map((g) => ({ muster: g.patternId, wiederholungen: g.repeats, laenge: laengen.get(g.patternId) ?? 0 })) };
}

/**
 * Der Lauf des Hörens, einer je Studio. Er kennt weder Leitung noch Seite, nur diese Wege:
 * @param {object} w  `stand()`: `{ name, revision }` des offenen Projekts oder `null`, wenn gerade nichts zu hören geht · `fertig()`: Alles Geschriebene
 *   ist bestätigt, und kein Auftrag läuft · `sende(wahl, beginnt)`: der Befehl mit Zusatz, gibt die Quittung (`beginnt`: bis eben klang etwas anderes) ·
 *   `zeige(dok)`: ein Stand für die Live-Anzeige · `meldung()`: die letzte Meldung der Zeitlinie · `stelle()`: wo sie gerade steht, in Takten ·
 *   `spiele(takt)`: die Datei ab hier · `halte()` · `klang()`: den Klang laden, still; `false`, wenn er schon da ist · `kennung`: dieses Fenster ·
 *   `sage(satz)`: warum es nicht ging.
 */
export function erstelleStueckHoeren({ stand, fertig, sende, zeige, meldung, stelle, spiele, halte, klang, kennung, sage, warte = (ms) => new Promise((r) => { setTimeout(r, ms); }) }) {
  /** Der jüngste Auftrag gilt; `an`: Es soll klingen; `davor`: wo die Datei stand,
     als es begann. */
  let auftrag = 0, nummer = 0, an = false, davor = null, bleibt = false, offen = null;
  const hoert = () => { const m = meldung(); return !!m?.spielend && String(m.revision ?? '').includes(`#bau-${kennung()}-`); };
  async function zurueck() { const takt = davor; davor = null; if (takt === null) await halte(); else await spiele(takt); }

  /** Spielt `projekt`, das aus dem Stand `von` gebaut ist, ab `takt`; ohne `takt` geht es weiter, wo es gerade ist. */
  async function hoere(von, projekt, takt = null) {
    // Lädt das Studio dazwischen den Klang neu (nach einem Schritt zurück), klingt kurz die Datei. Löst dieser Auftrag einen ab, der noch
    // unterwegs ist, gilt dessen Stelle.
    const mein = ++auftrag, lief = hoert(), hier = takt ?? (lief ? stelle() : offen?.takt) ?? 0, beginnt = !lief && (offen?.beginnt ?? true);
    offen = { takt: hier, beginnt };
    await fertig();
    if (mein !== auftrag) return false;
    const s = stand();
    if (!s) { offen = null; return false; }
    if (beginnt && !hoert()) davor = meldung()?.spielend && meldung().projekt === s.name ? stelle() ?? 0 : null;
    an = true; bleibt = false;
    for (let versuch = 0; ; versuch++) {
      const marke = `bau-${kennung()}-${++nummer}`;
      zeige({ projekt: s.name, revision: `${s.revision}#${marke}`, ...anzeigeVon(projekt) });
      try {
        await sende({ stueck: vorschauVon(von, projekt, marke), ...(takt === null && hoert() ? { nahtlos: true } : { abTakt: hier }) }, beginnt && !hoert());
        if (mein === auftrag) offen = null;
        if (!an && !bleibt && hoert()) await zurueck();
        return an;
      } catch (e) {
        if (mein !== auftrag) return false;
        if (e?.code === 'verworfen' && versuch < 4) { await warte(40 << versuch); continue; }
        // Trägt die Engine den Klang noch nicht, lädt ihn das Studio und fragt noch einmal.
        if (e?.code === 'badRequest' && !versuch && await klang()) continue;
        an = false; offen = null; sage(e?.message ?? String(e));
        return false;
      }
    }
  }
  return {
    hoere, hoert,
    /** Soll es klingen, und klingt es? Dann plant nach einem Schreiben der Vorschlag neu, nicht die Datei. */
    haelt: () => an && hoert(),
    async ende() { auftrag++; offen = null; const lief = hoert() && !bleibt; an = false; if (lief) await zurueck(); },
    /** Loslassen, ohne anzuhalten: Das Stück ist übernommen, oder der Vorschlag ist weg. Der nächste Plan der Datei spielt an derselben Stelle weiter. */
    loslassen() { auftrag++; offen = null; an = false; davor = null; bleibt = true; },
  };
}
