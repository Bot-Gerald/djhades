// Vier Chorstimmen über einer Akkordfolge.
//
// Jeder Akkord hat Hunderte Lagen.
const klasse = (t) => ((t % 12) + 12) % 12;

/** Was Chorstimmen ohne Mühe singen, wo sie am besten klingen, und wie stark sie einsetzen: Oberstimme und Bass tragen. */
export const STIMMEN = Object.freeze([
  { name: 'Bass', von: 40, bis: 60, mitte: 45, staerke: 86 },
  { name: 'Tenor', von: 48, bis: 67, mitte: 57, staerke: 78 },
  { name: 'Alt', von: 55, bis: 74, mitte: 64, staerke: 78 },
  { name: 'Sopran', von: 60, bis: 81, mitte: 70, staerke: 92 },
].map(Object.freeze));
/** Der mittlere Anschlag der vier. */
const MITTEL = STIMMEN.reduce((a, s) => a + s.staerke, 0) / STIMMEN.length;
const TAKT = 3840;
/** So weit greift ein Ton in seinen Nachfolger: Der Chor bindet, was sich überlappt. */
const BINDUNG = 60;
/** Was kürzer als ein Sechzehntel über einen Akkordwechsel ragt, setzt dort nicht neu an. */
const REST = 240;
/** So viele Lagen je Akkord gehen in die Suche. */
const LAGEN = 48;
/** So viele Akkorde behalten ihre Lagen und die Preise zwischen ihnen: Wer einen Akkord ändert, rechnet die anderen nicht neu. */
const GEMERKT = 40;
/** Eine Stimme springt höchstens eine Quinte. */
const WEIT = 7;
const NIE = 1e6;
/** Was es kostet, wenn eine Stimme ihre Mitte verlässt oder einen Halbton weit geht, und was es bringt, wenn sie liegen bleibt; von unten nach oben. */
const LAGE = [0.16, 0.12, 0.12, 0.2], WEG = [1, 1, 1, 1.4], LIEGT = [1.2, 1.2, 1.2, 1.6];
/**
 * Der Fuß des Chors. Spielt eine Bassspur die Grundtöne, singt der Chorbass eine ruhige Linie, gern auf der Terz. Trägt er selbst, steht er
 * auf dem Grundton und darf dafür springen.
 */
const FUSS = Object.freeze({ ruhig: { stufen: [0, 2, 12], weg: WEG[0], liegt: LIEGT[0] }, traegt: { stufen: [0, 6, 14], weg: 0.35, liegt: 0.5 } });

/**
 * Die besten Lagen eines Akkords, jede mit ihrem eigenen Preis. `N` sind seine Tonklassen: Grundton, Terz oder Vorhalt, Quinte, Farben. `deckel` ist der
 * tiefste lange Ton der Melodie, darunter bleibt der Sopran; `meide` sind lange Töne anderer Spuren.
 */
function lagen(N, grenzen, mitten, leitton, fuss, { deckel = 127, meide = [] } = {}) {
  const terz = N.length > 1 ? klasse(N[1] - N[0]) : 0, zahl = new Int8Array(N.length), aus = [];
  const orte = grenzen.map(([a, b], k) => {
    const l = [];
    for (let t = a; t <= b; t++) {
      const j = N.indexOf(klasse(t)); if (j < 0) continue;
      let w = LAGE[k] * Math.abs(t - mitten[k]) + (k === 3 ? 2.5 * Math.max(0, t - deckel + 1) : 0);
      for (const m of meide) { const d = Math.abs(m - t); if (d === 1 || d === 13) w += 5; }
      if (k === 0) w += fuss.stufen[Math.min(j, 2)] + LAGE[0] * Math.max(0, t - mitten[0] - 3);
      l.push({ t, j, w });
    }
    return l;
  });
  for (const b of orte[0]) for (const t of orte[1]) {
    const unten = t.t - b.t; if (unten < 5 || unten > 24) continue;
    const luft = b.w + t.w + (b.t < 48 && unten < 7 ? 6 : 0) + 0.25 * Math.max(0, 12 - unten);
    for (const a of orte[2]) {
      if (a.t <= t.t || a.t - t.t > 12) continue;
      for (const s of orte[3]) {
        if (s.t <= a.t || s.t - a.t > 12) continue;
        zahl.fill(0); zahl[b.j] += 1; zahl[t.j] += 1; zahl[a.j] += 1; zahl[s.j] += 1;
        let w = luft + a.w + s.w + (a.t - t.t > unten ? 2 : 0) + (!zahl[0] ? 10 : zahl[0] > 2 ? 2 : 0);
        if (N.length > 1) w += zahl[1] ? (zahl[1] - 1) * ((terz === 4 ? 6 : 3) + (N[1] === leitton ? 6 : 0)) : 14;
        if (N.length > 2) w += zahl[2] ? (zahl[2] - 1) * 1.5 : 2;
        for (let j = 3; j < N.length; j++) w += zahl[j] ? (zahl[j] - 1) * 8 : 10;
        aus.push({ v: [b.t, t.t, a.t, s.t], w });
      }
    }
  }
  return aus.sort((x, y) => x.w - y.w).slice(0, LAGEN);
}

/** Der Preis eines Schritts von Lage `p` nach Lage `q`. */
function schritt(p, q, fuss) {
  let k = 0, hoch = 0, tief = 0;
  for (let i = 0; i < 4; i++) {
    const d = q[i] - p[i], w = d < 0 ? -d : d;
    if (w > WEIT) return NIE;
    // Ein liegender Ton ist das Schönste, der Sopran geht Schritte, und einen Tritonus trifft niemand gern.
    if (!d) { k -= i ? LIEGT[i] : fuss.liegt; continue; }
    k += w * (i ? WEG[i] : fuss.weg) + (w === 6 ? 6 : 0);
    if (i === 3) { if (w > 2) k += 3 * (w - 2); } else if (i && w > 4) k += 2.5 * (w - 4);
    if (d > 0) hoch += 1; else tief += 1;
    // Keine Stimme geht über den Ton hinaus, den ihre Nachbarin eben verlässt.
    if ((i < 3 && q[i] > p[i + 1]) || (i > 0 && q[i] < p[i - 1])) k += 5;
  }
  for (let i = 0; i < 3; i++) for (let j = i + 1; j < 4; j++) {
    if ((q[i] - p[i]) * (q[j] - p[j]) <= 0) continue;
    const abstand = (q[j] - q[i]) % 12; if (abstand !== 0 && abstand !== 7) continue;
    if ((p[j] - p[i]) % 12 === abstand) k += 60; // Eine Parallele: Zwei Stimmen klängen wie eine.
    else if (i === 0 && j === 3 && Math.abs(q[3] - p[3]) > 2) k += 5; // Beide Außenstimmen springen in denselben leeren Klang.
  }
  return k + (hoch === 4 || tief === 4 ? 8 : 0);
}

const gemerkteLagen = new Map(), preise = new WeakMap();
/** Die Preise aller Schritte von den Lagen `p` zu den Lagen `q`, Zeile für Zeile. */
function tafel(p, q, fuss) {
  let je = preise.get(p); if (!je) preise.set(p, je = new WeakMap());
  let t = je.get(q); if (t) return t;
  je.set(q, t = new Float32Array(p.length * q.length));
  for (let i = 0, k = 0; i < p.length; i++) for (let j = 0; j < q.length; j++) t[k++] = schritt(p[i].v, q[j].v, fuss);
  return t;
}

/**
 * Der beste Weg durch `teil` (je Akkord seine Lagen) für jeden Ton, mit dem der Sopran beginnen kann; der billigste zuerst.
 */
function wege(teil, rund, fuss) {
  const n = teil.length, erste = teil[0], m0 = erste.length, best = new Map(), tafeln = teil.map((p, i) => (i + 1 < n ? tafel(p, teil[i + 1], fuss) : rund ? tafel(p, erste, fuss) : null));
  const rest = new Array(n), zurueck = new Float64Array(m0); rest[n - 1] = new Float64Array(teil[n - 1].length);
  for (let i = n - 2; i >= 0; i--) {
    const m = teil[i + 1].length, t = tafeln[i], danach = rest[i + 1], r = rest[i] = new Float64Array(teil[i].length).fill(Infinity);
    for (let p = 0, z = 0; p < r.length; p++) for (let q = 0; q < m; q++, z++) { const k = t[z] + teil[i + 1][q].w + danach[q]; if (k < r[p]) r[p] = k; }
  }
  if (rund) for (let a = 0; a < m0; a++) { let k = Infinity; for (let z = a; z < tafeln[n - 1].length; z += m0) if (tafeln[n - 1][z] < k) k = tafeln[n - 1][z]; zurueck[a] = k; }
  for (const { a, mindestens } of erste.map((l, a) => ({ a, mindestens: l.w + rest[0][a] + zurueck[a] })).sort((x, y) => x.mindestens - y.mindestens)) {
    const ton = klasse(erste[a].v[3]), grenze = best.get(ton)?.preis ?? Infinity; if (mindestens >= grenze) continue;
    let kosten = new Float64Array(m0).fill(Infinity); const her = []; kosten[a] = erste[a].w;
    for (let i = 1; i < n; i++) {
      const m = teil[i].length, neu = new Float64Array(m).fill(Infinity), von = new Int16Array(m), t = tafeln[i - 1];
      for (let p = 0; p < kosten.length; p++) { const k0 = kosten[p]; if (k0 + rest[i - 1][p] + zurueck[a] >= grenze) continue; for (let q = 0, z = p * m; q < m; q++, z++) { const k = k0 + t[z]; if (k < neu[q]) { neu[q] = k; von[q] = p; } } }
      for (let q = 0; q < m; q++) neu[q] += teil[i][q].w;
      kosten = neu; her.push(von);
    }
    let ende = -1, preis = grenze;
    for (let p = 0; p < kosten.length; p++) { const k = kosten[p] + (rund ? tafeln[n - 1][p * m0 + a] : 0); if (k < preis) { preis = k; ende = p; } }
    if (ende >= 0) best.set(ton, { preis, ende, her });
  }
  return [...best.values()].sort((x, y) => x.preis - y.preis);
}

/**
 * Die Sätze über `akkorde`, der beste zuerst; jeder beginnt mit einem anderen Ton im Sopran. `akkorde` nennt je Akkord seine Tonklassen (Grundton zuerst) oder
 * null, wo keiner steht; ein Satz ist je Akkord vier Töne von unten nach oben (oder null).
 * `umfang` ist der des Geräts, `hoeher` rückt den Chor in kleinen Terzen, `kreis` schließt das Ende an den Anfang, `bassDa` sagt, dass eine Bassspur die
 * Grundtöne spielt, `ueber` nennt je Akkord, was die anderen Spuren halten (`{ deckel, meide }`).
 */
export function chorsatz({ akkorde, umfang: [u, o] = [0, 127], leitton = -1, hoeher = 0, kreis = true, bassDa = false, ueber = [] }) {
  // Spielt das Gerät höher oder tiefer als ein Chor, zieht der ganze Chor in Oktaven um.
  let heben = 0; while (heben > -48 && STIMMEN[3].von + heben > o - 7) heben -= 12; while (heben < 48 && STIMMEN[0].bis + heben < u + 7) heben += 12;
  const grenzen = STIMMEN.map((s) => [Math.max(u, s.von + heben), Math.min(o, s.bis + heben)]), mitten = STIMMEN.map((s) => s.mitte + heben + 3 * hoeher), fuss = bassDa ? FUSS.ruhig : FUSS.traegt;
  const spalten = akkorde.map((N, i) => {
    if (!N?.length) return [];
    const z = `${N}|${grenzen}|${mitten}|${leitton}|${bassDa}|${ueber[i]?.deckel ?? ''}|${ueber[i]?.meide ?? ''}`, l = gemerkteLagen.get(z) ?? lagen(N, grenzen, mitten, leitton, fuss, ueber[i]);
    gemerkteLagen.delete(z); gemerkteLagen.set(z, l); if (gemerkteLagen.size > GEMERKT) gemerkteLagen.delete(gemerkteLagen.keys().next().value);
    return l;
  });
  let saetze = null;
  // Wo ein Akkord fehlt, setzt der Chor aus und beginnt neu; die Wahl der Oberstimme gilt dem ersten Stück.
  for (let a = 0; a < spalten.length; a++) {
    if (!spalten[a].length) continue;
    let e = a; while (e + 1 < spalten.length && spalten[e + 1].length) e += 1;
    const teil = spalten.slice(a, e + 1), liste = wege(teil, kreis && teil.length === spalten.length && teil.length > 1, fuss);
    const trage = (satz, w) => { for (let i = teil.length - 1, p = w.ende; i >= 0; i--) { satz[a + i] = teil[i][p].v; if (i) p = w.her[i - 1][p]; } return satz; };
    if (saetze) for (const satz of saetze) trage(satz, liste[0]); else saetze = liste.map((w) => trage(akkorde.map(() => null), w));
    a = e;
  }
  return saetze ?? [akkorde.map(() => null)];
}

/** Die Stücke eines Griffs, je Akkord eines; ein kurzer Überhang gehört zu dem, woran er hängt. */
function stuecke(g, teile, satz) {
  const l = [];
  teile.forEach((t, i) => { const von = Math.max(t.start, g.start), bis = Math.min(t.start + t.dauer, g.start + g.dauer); if (bis > von) l.push({ von, bis, v: satz[i] }); });
  while (l.length > 1) {
    const i = l.findIndex((x) => x.bis - x.von < REST); if (i < 0) break;
    if (i) l[i - 1].bis = l[i].bis; else l[1].von = l[0].von;
    l.splice(i, 1);
  }
  return l;
}

/**
 * Der Satz als Wunschnoten `{ start, dauer, ton, staerke, stimme }`. `teile` sind `{ start, dauer }` je Akkord. Wer seinen Ton behält, singt
 * eine lange Note, wer weitergeht, bindet in die nächste; alle vier Takte atmet der Chor, wenn dort ohnehin niemand weitergeht.
 */
export function chorNoten(satz, teile, griffe = null, staerke = MITTEL) {
  if (!teile.length) return [];
  const aus = [], anfang = teile[0].start, letzter = teile.at(-1), bogen = 4 * TAKT;
  for (const g of griffe ?? [{ start: anfang, dauer: letzter.start + letzter.dauer - anfang, staerke }]) {
    let offen = null;
    for (const { von, bis, v } of stuecke(g, teile, satz)) {
      if (!v) { offen = null; continue; }
      for (let a = von; a < bis;) {
        const b = griffe ? bis : Math.min(bis, anfang + (Math.floor((a - anfang) / bogen) + 1) * bogen), atmet = a > von;
        offen = v.map((ton, k) => {
          const alt = atmet ? null : offen?.[k];
          if (alt?.ton === ton) { alt.dauer = b - alt.start; return alt; }
          // Übernimmt eine andere Stimme den Ton, bindet nichts: Er klänge sonst zweimal.
          if (alt && !v.includes(alt.ton)) alt.dauer += BINDUNG;
          const n = { start: a, dauer: b - a, ton, staerke: Math.round(Math.min(127, STIMMEN[k].staerke * g.staerke / MITTEL)), stimme: k }; aus.push(n); return n;
        });
        a = b;
      }
    }
  }
  return aus.sort((x, y) => x.start - y.start || x.ton - y.ton);
}
