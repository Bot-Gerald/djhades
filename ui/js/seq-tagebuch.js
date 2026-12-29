// Griffe, die ein Neuladen überleben.
//
// Eine Note steht sofort im Bild und erst nach der Quittung der Engine in der Datei.

const VOR = 'hades-seq-offen:', FRIST_MS = 10 * 60_000;

export function erstelleTagebuch({ speicher = globalThis.localStorage, schloesser = globalThis.navigator?.locks, jetzt = () => Date.now(),
  kennung = globalThis.crypto?.randomUUID?.() ?? `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}` } = {}) {
  const geht = !!(speicher && schloesser?.request && schloesser?.query);
  const schluessel = (projekt) => `${VOR}${encodeURIComponent(projekt)}:${kennung}`, schloss = (wer) => `${VOR}fenster:${wer}`;
  let gehalten = false, steht = null;
  return {
    /** Die wartenden Lose dieses Fensters; eine leere Liste räumt den Eintrag weg. */
    schreibe(projekt, lose) {
      if (!geht) return;
      const k = projekt ? schluessel(projekt) : null;
      try {
        if (steht && steht !== k) { speicher.removeItem(steht); steht = null; }
        if (!k || !lose.length) { if (steht) speicher.removeItem(steht); steht = null; return; }
        if (!gehalten) { gehalten = true; Promise.resolve(schloesser.request(schloss(kennung), () => new Promise(() => {}))).catch(() => {}); }
        speicher.setItem(k, JSON.stringify({ zeit: jetzt(), lose })); steht = k;
      } catch { /* Ein voller Speicher hält keinen Griff auf. */ }
    },
    /** Die Lose toter Fenster zu diesem Stück, die ältesten zuerst; was abgelaufen ist, fällt dabei weg. */
    async nachlass(projekt) {
      if (!geht) return [];
      const lebt = new Set(((await schloesser.query())?.held ?? []).map((l) => l.name)), gefunden = [];
      for (const k of Array.from({ length: speicher.length }, (_, i) => speicher.key(i))) {
        if (!k?.startsWith(VOR)) continue;
        const [fuer, wer] = k.slice(VOR.length).split(':');
        if (wer === kennung || lebt.has(schloss(wer))) continue;
        let buch = null;
        try { buch = JSON.parse(speicher.getItem(k)); } catch { /* unlesbar: weg damit */ }
        const frisch = Array.isArray(buch?.lose) && Math.abs(jetzt() - buch.zeit) < FRIST_MS, meins = fuer === encodeURIComponent(projekt);
        if (frisch && !meins) continue;
        speicher.removeItem(k);
        if (frisch) gefunden.push(buch);
      }
      return gefunden.sort((a, b) => a.zeit - b.zeit).flatMap((b) => b.lose);
    },
  };
}
