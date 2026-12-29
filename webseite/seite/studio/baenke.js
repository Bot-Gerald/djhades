// Die Klangbänke: kleine Fassungen der Aufnahmen für Chor, Orchester, Gitarre, Klavier und Schlagwerk (`webseite/klangbaenke.py`).
// Jede kommt einmal, und erst dann, wenn ein Klang sie braucht.

/** Der Ordner der Aufnahmen, vom Studio aus. Seinen Namen setzt der Bau ein: Er ändert sich nur, wenn sich eine Aufnahme ändert. */
export const KLANG = '../../@klang@/';
/** Reihenfolge und Zahlen wie im Regler `sample.bank`. `mib`: was dafür durch die Leitung geht. */
export const BAENKE = [
  ['chor-frei', 'Chor', 2.4], ['geige', 'Geige', 1.1], ['streicher', 'Streicher', 1.8], ['trompete', 'Trompete', 1.4], ['blech', 'Blech', 0.9],
  ['gitarre', 'Gitarre', 1.1], ['schlagwerk', 'Schlagwerk', 1.9], ['klavier', 'Klavier', 1.0], ['orgel', 'Orgel', 1.8],
].map(([kennung, name, mib], nummer) => ({ nummer, kennung, name, mib, zustand: 'ruht', satz: null, wach: false, bytes: 0, zusage: null }));

export const bankStand = () => BAENKE.map(({ nummer, kennung, name, mib, zustand, satz, wach }) => ({ nummer, kennung, name, mib, zustand, satz, wach }));

/** Welche Bänke dieser Klang braucht; die wichtigste zuerst. */
export function baenkeFuer(art, parameter) {
  if (art === 'tutti') return [0, 2, 4];
  if (art === 'slicer') return parameter['slice.stretch'] >= 3.5 ? [0] : [];
  const nr = parameter['sample.bank'];
  return Number.isFinite(nr) && BAENKE[Math.round(nr)] ? [Math.round(nr)] : [];
}

/** Lädt eine Bank und legt sie in den Kern. `beiStand` läuft bei jedem Stück, das ankommt. */
export function ladeBank(nummer, werk, wo, beiStand) {
  const b = BAENKE[nummer];
  b.zusage ??= (async () => {
    b.zustand = 'laedt'; b.satz = null; b.bytes = 0;
    beiStand();
    try {
      const antwort = await fetch(new URL(`${KLANG}${b.kennung}.bank`, wo));
      if (!antwort.ok) throw new Error(`HTTP ${antwort.status}`);
      const teile = [];
      for (const leser = antwort.body.getReader(); ;) {
        const { done, value } = await leser.read();
        if (done) break;
        teile.push(value); b.bytes += value.length; beiStand();
      }
      const roh = new Uint8Array(b.bytes);
      let ab = 0;
      for (const t of teile) { roh.set(t, ab); ab += t.length; }
      const lang = new DataView(roh.buffer).getUint32(0, true), kopf = roh.slice(4, 4 + lang).buffer, kanaele = JSON.parse(new TextDecoder().decode(kopf)).kanaele;
      await werk.bank(nummer, kopf, await entpacke(roh.subarray(4 + lang), kanaele));
      b.zustand = 'bereit'; b.wach = true;
    } catch (fehler) {
      b.zustand = 'fehlt'; b.satz = String(fehler?.message ?? fehler);
      b.zusage = null;   // der nächste Ruf versucht es neu
      console.error('Klangbank', b.kennung, fehler);
    }
    beiStand();
  })();
  return b.zusage;
}

/** Differenzen je Kanal, erst alle hohen, dann alle niedrigen Bytes, gepackt: zurück zu den Tönen. */
async function entpacke(gepackt, kanaele) {
  const strom = new Blob([gepackt]).stream().pipeThrough(new DecompressionStream('deflate'));
  const b = new Uint8Array(await new Response(strom).arrayBuffer()), n = b.length / 2, aus = new Int16Array(n);
  for (let c = 0; c < kanaele; c += 1) {
    let wert = 0;
    for (let i = c; i < n; i += kanaele) { wert = (wert + (b[i] << 8) + b[n + i]) & 0xffff; aus[i] = wert; }
  }
  return aus;
}
