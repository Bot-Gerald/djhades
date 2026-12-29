// Der Ton eines ganzen Stücks: macht aus dem kleinen Format die Nachrichten für das Klangwerk (`klangwerk.js`). Kein DOM, keine Einfuhr: läuft
// auf der Seite und in Node.

/** Ein Takt sind vier Viertel zu 960 Ticks. */
export const TAKT = 3840;
/** Reihenfolge der Regler des Verzerrers im Kern (`PARAMETERS` in `engine/src/audio/dsp/verzerrerkette.rs`) mit ihren Vorgaben; `mix` steht zuletzt. */
export const VERZERRER = [['splitHz', 150], ['bodyDb', 0], ['biteHz', 500], ['distortionDb', 24], ['hardness', 0.25], ['asymmetry', 0.15], ['toneHz', 6500], ['tightness', 0.5], ['mix', 0.8]];
/** Statt eines Reglerplatzes: der Pegel der Spur. */
export const PEGEL = 255;

const bytes = (s) => new TextEncoder().encode(s).buffer;
const tafeln = new WeakMap();
/** Die Klangarten des Katalogs: Name → `{ nr, parameter, platz }`. */
function klangarten(katalog) {
  if (!tafeln.has(katalog)) tafeln.set(katalog, new Map(katalog.klangarten.map((k, nr) => [k.name, { nr, parameter: k.parameter, platz: new Map(k.parameter.map((p, i) => [p.id, i])) }])));
  return tafeln.get(katalog);
}

/** Was da sein muss, bevor es klingt: die Nummern der Klangbänke (wie in `baenke.js`) und ob der Kern seine Wellentafeln rechnen soll ({ t: 'tafeln' }). */
export function bedarf(stueck) {
  const baenke = new Set(), arten = stueck.spuren.map((s) => s.klang?.name);
  for (const { klang } of stueck.spuren) {
    if (klang?.name === 'bankpoly') baenke.add(Math.round(klang.werte['sample.bank'] ?? 0));
    if (klang?.name === 'tuttipoly') for (const b of [0, 2, 4]) baenke.add(b);
  }
  return { baenke: [...baenke], tafeln: arten.includes('wavepoly') };
}

/** Eine Spur auf ihren Platz: Klang, Zufall, Isolator, Verzerrer, ihr Zug im Mischer und ihre Fahrten. */
export function stelleSpur(s, platz, katalog) {
  const k = klangarten(katalog).get(s.klang.name);
  if (!k) throw new Error(`Die Klangart „${s.klang.name}“ gibt es nicht.`);
  const v = s.kette?.find((e) => e.art === 'distortionChain');
  return [
    { t: 'art', spur: platz, art: k.nr, werte: Float32Array.from(k.parameter, (p) => s.klang.werte[p.id] ?? p.vorgabe) },
    { t: 'gruppe', spur: platz, gruppe: s.gruppe ?? 0 },
    { t: 'saat', spur: platz, saat: s.saat ?? 0 },
    ...(s.eq ? [{ t: 'eq', spur: platz, faktoren: s.eq }] : []),
    ...(v ? [{ t: 'kette', spur: platz, werte: VERZERRER.map(([n, vorgabe]) => (n === 'mix' ? v.mix : v.werte[n]) ?? vorgabe) }] : []),
    zugVon(s, platz),
    ...(s.fahrten?.length ? [fahrten({ spuren: [s] }, katalog, () => platz)] : []),
  ];
}
/** Der Zug einer Spur im Mischer, wie ihn das Stück stellt. */
export const zugVon = (s, platz) => ({ t: 'zug', spur: platz, pegel: s.pegelDb ?? 0, pan: s.pan ?? 0, raum: s.raum ?? 0, echo: s.echo ?? 0, duck: s.duckDb ?? 0, fader: s.zugDb ?? 0 });

/** Der Zufall einer Spur, nachdem alles vor diesem Tick gespielt ist (`splitmix32` der Engine, einmal je Anschlag): die `saat` für einen
 *  Ausschnitt, dessen Schläge klingen sollen wie an ihrer Stelle im Stück. */
export function saatAb({ saat, noten: n }, tick) {
  let z = saat;
  for (let k = 0; k < n.length && n[k] < tick; k += 4) {
    z = (z + 0x9e3779b9) | 0; z = Math.imul(z ^ (z >>> 16), 0x85ebca6b); z = Math.imul(z ^ (z >>> 13), 0xc2b2ae35); z = (z ^ (z >>> 16)) >>> 0 || 1;
  }
  return z;
}

/** Alle Noten des Stücks, je zwölf Bytes: Tick, Länge (0: der Klang endet selbst), Spur, Ton, Stärke, Silbe. Auf demselben Tick geht es nach der
 *  Spur, wie in der Engine: Davon hängt ab, welche Hat die andere abschneidet. */
export function noten(stueck, platzVon = (i) => i) {
  const alle = [];
  stueck.spuren.forEach((s, i) => { if (s.klang) for (let k = 0; k < s.noten.length; k += 4) alle.push([s.noten[k], s.einmal ? 0 : s.noten[k + 1], i, s.noten[k + 2], s.noten[k + 3]]); });
  alle.sort((a, b) => a[0] - b[0] || a[2] - b[2]);
  const v = new DataView(new ArrayBuffer(12 * alle.length));
  alle.forEach(([tick, laenge, i, ton, staerke], k) => {
    v.setUint32(12 * k, tick, true); v.setUint32(12 * k + 4, laenge, true);
    v.setUint8(12 * k + 8, platzVon(i)); v.setUint8(12 * k + 9, ton); v.setUint8(12 * k + 10, staerke);
  });
  return { t: 'muster', ticks: stueck.takte * TAKT, daten: v.buffer };
}

/** Fahrten: je Bahn Spur, Reglerplatz, Zahl der Punkte, dann Tick und Wert je Punkt. Sie ersetzen die alten auf den Spuren, die hier vorkommen. */
export function fahrten(stueck, katalog, platzVon = (i) => i) {
  const arten = klangarten(katalog), bahnen = [];
  stueck.spuren.forEach((s, i) => {
    for (const f of s.fahrten ?? []) {
      const platz = f.ziel === 'linearGain' ? PEGEL : arten.get(s.klang.name).platz.get(f.ziel);
      if (platz === undefined) throw new Error(`${s.name}: Den Regler „${f.ziel}“ gibt es nicht.`);
      bahnen.push([platzVon(i), platz, f.punkte]);
    }
  });
  const v = new DataView(new ArrayBuffer(4 * bahnen.reduce((n, b) => n + 3 + b[2].length, 0)));
  let ort = 0;
  for (const [spur, platz, punkte] of bahnen) {
    for (const x of [spur, platz, punkte.length / 2]) { v.setUint32(ort, x, true); ort += 4; }
    for (let k = 0; k < punkte.length; k += 2) { v.setUint32(ort, punkte[k], true); v.setFloat32(ort + 4, punkte[k + 1], true); ort += 8; }
  }
  return { t: 'fahrten', daten: v.buffer };
}

/** Die Mischung: Tempo, Regler von Raum, Echo, ihrem Hochpass, Pumpen und Summe, und wessen Schlag pumpt. */
export function mischung(stueck, platzVon = (i) => i) {
  const { mix } = stueck, quelle = mix ? stueck.spuren.findIndex((s) => s.id === mix.quelle) : -1;
  return [
    { t: 'tempo', bpm: stueck.bpm },
    ...Object.entries({ 'duck.depthDb': mix?.rueckwegDb ?? 0, ...mix?.regler }).map(([kennung, wert]) => ({ t: 'effekt', kennung: bytes(kennung), wert })),
    { t: 'schluessel', spur: quelle < 0 ? 255 : platzVon(quelle) },
  ];
}

/**
 * Stellt das Klangwerk ganz auf dieses Stück um. Was gerade klingt, bricht dabei ab. `platzVon`: auf welchen der 64 Plätze eine Spur kommt
 * (Vorgabe: der Reihe nach ab 0).
 */
export function stelleStueck(stueck, katalog, { platzVon = (i) => i } = {}) {
  if (!stueck.mix) throw new Error(`${stueck.titel}: Dieses Stück spielt mit den alten Klängen; der Kern im Browser kennt nur die Geräte.`);
  return {
    liste: [{ t: 'grund' }, ...mischung(stueck, platzVon), ...stueck.spuren.flatMap((s, i) => stelleSpur(s, platzVon(i), katalog)), noten(stueck, platzVon), { t: 'schwinge' }],
    platz: new Map(stueck.spuren.map((s, i) => [s.id, platzVon(i)])),
  };
}

/**
 * Spielt ab einem Takt (gezählt ab 1). Mit `takte` laufen so viele rund, ohne läuft das ganze Stück; `einmal`: Am Ende ist Schluss. Läuft es
 * schon, springt es dorthin.
 */
export function spiele({ abTakt = 1, abTick = (abTakt - 1) * TAKT, takte = 0, einmal = false } = {}) {
  return [kreis({ abTakt: abTick / TAKT + 1, takte, einmal }), { t: 'start', ab: abTick }];
}
/** Welche Takte rundlaufen, auch mitten im Lauf; ohne `takte` das ganze Stück. */
export const kreis = ({ abTakt = 1, takte = 0, einmal = false } = {}) => ({ t: 'kreis', von: takte ? (abTakt - 1) * TAKT : 0, bis: takte ? (abTakt - 1 + takte) * TAKT : 0, einmal });

/** Wo eine Fahrt an einem Tick steht, zum Anzeigen: gerade zwischen den Punkten, mit `log` in Oktaven (so fährt der Kern jeden Regler, dessen
 *  `kurve` im Katalog „log“ heißt). Ein Pegel (`linearGain`) bleibt zwischen zwei Punkten stehen. */
export function wertBei({ ziel, punkte }, tick, log = false) {
  let a = 0, b = punkte.length / 2 - 1;
  if (tick <= punkte[0]) return punkte[1];
  while (a < b) { const m = (a + b + 1) >> 1; if (punkte[2 * m] <= tick) a = m; else b = m - 1; }
  const [von, w] = [punkte[2 * a], punkte[2 * a + 1]], [bis, z] = [punkte[2 * a + 2], punkte[2 * a + 3]];
  if (bis === undefined || ziel === 'linearGain') return w;
  const t = (tick - von) / (bis - von);
  return log ? w * (z / w) ** t : w + (z - w) * t;
}
