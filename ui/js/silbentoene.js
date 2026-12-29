// Aus einer gesungenen Zeile werden Noten: wo jede Silbe beginnt und endet, und welchen Ton sie trägt.
//
// Eingang ist, was die Engine über die Aufnahme weiß: die Melodielinie (`stimmAuftrag({ umfang: 'lesen' })`, ein Wert je 20 ms als
// MIDI mit Bruchteil, 0 heißt stimmlos), der Pegel dazu und die Einsätze (`/schnitt-slices`) mit ihrer Stärke.
import { aufTonart, inTonart } from './tonart.js';

/** Was ein Tonwechsel kostet (Halbtöne mal Rahmen) und der Anteil davon an einem Einsatz und an einer Lücke; weiter als `KAPPE`
 * (Halbtöne) zählt kein Ausreißer; so fein liegen die gesuchten Töne. */
const WECHSEL = 5, AN_EINSATZ = 0.65, AN_LUECKE = 0.35, KAPPE = 3.2, STUFE = 0.25;
/** Ein stimmloses Stück ab so vielen Rahmen ist eine Lücke, wenn es darin so viel leiser wird (dB): Sonst hat nur die Tonsuche ausgesetzt.
 * Ab `PAUSE` Rahmen ist es immer eine. */
const LUECKE = 2, SENKE_DB = 6, PAUSE = 8;
/** Kürzer (Rahmen) ist es ein Schleifer und gehört zu seinem Nachbarn; ab `EIGEN` Rahmen ein eigener kurzer Ton, wenn er durch eine Lücke
 * oder so viele Halbtöne von beiden getrennt ist. Leiser als `LEISE_DB` singt niemand mehr. */
const KURZ = 6, EIGEN = 3, FERN = 1.5, LEISE_DB = -27;
/** So tief ist ein Pegeltal zwischen zwei Silben (dB): allein, neben einem Einsatz, und an einem kräftigen Einsatz in gerade Gesungenem;
 * immer tiefer als das übliche Tal dieses Tons mal `AUFFAELLIG`. So viele Rahmen bleibt jede Silbe lang. */
const TAL_DB = 4.4, TAL_EINSATZ_DB = 3, TAL_GERADE_DB = 1, KRAEFTIG = 30, GERADE = 0.4, AUFFAELLIG = 1.5, RAND = 6;
/** Darunter ist Ruhe (Anteil des lautesten Rahmens). So lange reicht ein Mitlaut vor seinen Ton und ein Auslaut dahinter (Rahmen). */
const RUHE = 0.03, ANLAUT = 12, AUSLAUT = 8;
/** Gesprochen ist es, wenn der Ton in der mittleren Silbe weiter gleitet als so viele Halbtöne und insgesamt weniger als diesen Teil der Zeit
 * steht. Gemessen: gesungen 0,3 bis 0,8 und 50 bis 80 %, gesprochen 1,2 und 27 %. Im Zweifel gilt es als gesungen. */
const GLEITET = 1, STEHT = 0.36;

const median = (l) => { if (!l.length) return 0; const s = Float64Array.from(l).sort(), m = s.length >> 1; return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; };

/**
 * Die Silben einer Aufnahme: `{ silben: [{ von, bis, ton, dauer }], gesprochen, stimmhaft }`, Zeiten in Sekunden ab dem Anfang des
 * gelesenen Stücks. `von` schließt den Mitlaut ein, `bis` den Auslaut; `dauer` ist die stimmhafte Zeit, `stimmhaft` ihr Anteil am Ganzen.
 * `linie`: `{ schrittS, vorher, pegel }`; `einsaetze`: `[{ s, staerke }]`.
 */
export function silbenAus(linie, einsaetze = []) {
  const x = linie?.vorher ?? [], n = x.length, h = linie?.schrittS || 0.02, klang = Array.from({ length: n }, (_, i) => linie.pegel?.[i] ?? 0), db = klang.map((v) => 20 * Math.log10(Math.max(v, 0.005)));
  const idx = [], ein = new Map(), genau = new Map();
  for (let i = 0; i < n; i += 1) if (x[i] > 0) idx.push(i);
  for (const { s, staerke } of einsaetze) { const k = Math.round(s / h); if (!(ein.get(k) >= staerke)) { ein.set(k, staerke); genau.set(k, s); } }
  if (!idx.length) return { silben: [], gesprochen: false, stimmhaft: 0 };
  const einsatzBei = (i) => (ein.has(i) ? i : ein.has(i - 1) ? i - 1 : ein.has(i + 1) ? i + 1 : -1);
  const spitze = (a, b) => { let s = -99; for (let i = Math.max(0, a); i < Math.min(n, b); i += 1) s = Math.max(s, db[i]); return s; };
  const leiseste = (a, b) => { let m = a; for (let i = a; i < b; i += 1) if (db[i] < db[m]) m = i; return m; };
  /** Ob zwischen zwei stimmhaften Stellen wirklich etwas aufhört. */
  const getrennt = (a, b) => b - a >= PAUSE || (b - a >= LUECKE && Math.min(spitze(a - 6, a), spitze(b, b + 6)) - db[leiseste(a, b)] >= SENKE_DB);
  const gesungen = (a, b) => { const l = []; for (let i = a; i < b; i += 1) if (x[i] > 0) l.push(x[i]); return l; };

  /** Der Ton steht, wo sich die über ein Vibrato gemittelte Linie in einer Fünftelsekunde kaum bewegt. */
  function steht() {
    let ja = 0, alle = 0;
    const mittel = (i) => { let s = 0, z = 0; for (let k = i - 5; k <= i + 5; k += 1) if (x[k] > 0) { s += x[k]; z += 1; } return z > 5 ? s / z : NaN; };
    for (const i of idx) { const d = Math.abs(mittel(i + 5) - mittel(i - 5)); if (Number.isFinite(d)) { alle += 1; if (d < 0.5) ja += 1; } }
    return alle ? ja / alle : 0;
  }

  /** Wie weit der Ton in einem Stück gleitet: die Steigung seiner Ausgleichsgeraden mal seine Länge. Ein Vibrato hebt sich darin auf. */
  function gleitet({ a, b }) {
    let z = 0, mt = 0, mx = 0, oben = 0, unten = 0;
    for (let i = a; i < b; i += 1) if (x[i] > 0) { z += 1; mt += i; mx += x[i]; }
    for (let i = a; i < b; i += 1) if (x[i] > 0) { oben += (i - mt / z) * (x[i] - mx / z); unten += (i - mt / z) ** 2; }
    return z >= KURZ ? Math.abs(oben / unten) * z : null;
  }

  /** Zurück kommen Stücke `{ a, b }` in Rahmen. */
  function toene() {
    let unten = Infinity, oben = -Infinity;
    for (const i of idx) { unten = Math.min(unten, x[i]); oben = Math.max(oben, x[i]); }
    const zahl = Math.ceil((oben - unten) / STUFE) + 1, woher = [];
    let kosten = new Float64Array(zahl);
    idx.forEach((i, t) => {
      const davor = t ? idx[t - 1] + 1 : i, gewicht = Math.min(1, Math.max(0.2, (db[i] + 35) / 15)), neu = new Float64Array(zahl), von = new Int16Array(zahl);
      const wechsel = i - davor >= PAUSE ? 0 : WECHSEL * (getrennt(davor, i) ? AN_LUECKE : einsatzBei(i) >= 0 ? AN_EINSATZ : 1);
      let bester = 0;
      for (let k = 1; k < zahl; k += 1) if (kosten[k] < kosten[bester]) bester = k;
      const teuer = t ? kosten[bester] + wechsel : Infinity;
      for (let k = 0; k < zahl; k += 1) { von[k] = teuer < kosten[k] ? bester : k; neu[k] = Math.min(teuer, kosten[k]) + gewicht * Math.min(KAPPE, Math.abs(x[i] - unten - k * STUFE)); }
      kosten = neu; woher.push(von);
    });
    let k = kosten.indexOf(Math.min(...kosten));
    const stufe = new Int16Array(idx.length), st = [];
    for (let t = idx.length - 1; t >= 0; t -= 1) { stufe[t] = k; k = woher[t][k]; }
    idx.forEach((i, t) => { const l = st.at(-1); if (l && stufe[t] === stufe[t - 1] && i - l.b < PAUSE) l.b = i + 1; else st.push({ a: i, b: i + 1 }); });
    return st;
  }
  /** Gesprochenes hat keine gehaltenen Töne: Dort trennen nur die Lücken. */
  function luecken() {
    const st = [];
    for (const i of idx) { const l = st.at(-1); if (l && !getrennt(l.b, i)) l.b = i + 1; else st.push({ a: i, b: i + 1 }); }
    return st;
  }
  /** Ein Schleifer hängt an dem Ton, zu dem er führt; ein kurzer Ton zwischen Lücken bleibt für sich; Knarren und Hauch fallen weg. */
  function ohneSchleifer(st) {
    const ton = (t) => median(gesungen(t.a, t.b));
    for (let i = 0; i < st.length;) {
      const t = st[i], v = st[i - 1], d = st[i + 1], lang = gesungen(t.a, t.b).length;
      if (lang >= KURZ || st.length < 2) { i += 1; continue; }
      const m = ton(t), zuV = v ? Math.abs(m - ton(v)) : 99, zuD = d ? Math.abs(m - ton(d)) : 99, lautGenug = spitze(t.a, t.b) > LEISE_DB;
      const vorn = !v || getrennt(v.b, t.a), hinten = !d || getrennt(t.b, d.a);
      if (lautGenug && lang >= EIGEN && (vorn || hinten) && (vorn || zuV > FERN) && (hinten || zuD > FERN) && Math.min(zuV, zuD) >= 1.2) { i += 1; continue; }
      const anV = v && t.a - v.b <= 2, anD = d && d.a - t.b <= 2;
      if (anD && (!anV || zuD <= zuV + 2)) { d.a = t.a; st.splice(i, 1); } else if (anV) { v.b = t.b; st.splice(i, 1); i = Math.max(0, i - 1); } else if (lang <= EIGEN || !lautGenug) st.splice(i, 1); else i += 1;
    }
    for (let i = 0; i + 1 < st.length;) { if (!getrennt(st[i].b, st[i + 1].a) && st[i + 1].a - st[i].b < PAUSE && Math.abs(ton(st[i]) - ton(st[i + 1])) < 0.5) { st[i].b = st[i + 1].b; st.splice(i + 1, 1); } else i += 1; }
    return st;
  }
  function anMitlauten({ a, b }) {
    const xs = gesungen(a, b), m = median(xs), gerade = 1.48 * median(xs.map((v) => Math.abs(v - m))) < GERADE;
    const tief = (i) => Math.min(spitze(i - 8, i), spitze(i + 1, i + 9)) - db[i], taeler = [];
    for (let i = a + 2; i < b - 2; i += 1) if (db[i] <= db[i - 1] && db[i] < db[i + 1] && db[leiseste(i - 2, i + 3)] === db[i] && tief(i) > 1) taeler.push(tief(i));
    const ueblich = AUFFAELLIG * median(taeler), offen = [[a, b]], aus = [];
    while (offen.length) {
      const [von, bis] = offen.pop();
      let best = null;
      for (let i = von + RAND; i < bis - RAND; i += 1) {
        const t = tief(i), e = einsatzBei(i);
        let l = 0;
        while (i + l < bis && !(x[i + l] > 0)) l += 1;
        const wert = l >= LUECKE && t >= SENKE_DB ? 10 + t : t >= ueblich && t >= (e >= 0 ? TAL_EINSATZ_DB : TAL_DB) ? t : gerade && ein.get(i) >= KRAEFTIG && t >= TAL_GERADE_DB ? t : 0;
        if (wert && !(best?.wert >= wert)) best = { i, wert };
      }
      if (best) offen.push([best.i, bis], [von, best.i]); else aus.push({ a: von, b: bis });
    }
    return aus;
  }

  const gehalten = ohneSchleifer(toene()), gesprochen = median(gehalten.map(gleitet).filter((w) => w !== null)) > GLEITET && steht() < STEHT;
  const teile = (gesprochen ? ohneSchleifer(luecken()) : gehalten).flatMap(anMitlauten).filter((t) => gesungen(t.a, t.b).length >= EIGEN).sort((p, q) => p.a - q.a);
  // Ein Einsatz dort sagt es auf die Millisekunde.
  const rand = teile.map((t, i) => {
    const davor = teile[i - 1]?.b ?? 0;
    let von = t.a;
    if (i && von <= davor) von = leiseste(Math.max(teile[i - 1].a + 1, von - 2), Math.min(t.b, von + 3));
    while (von > davor && t.a - von < ANLAUT && klang[von - 1] > RUHE) von -= 1;
    if (i && von === davor && davor < t.a) von = leiseste(davor, t.a);
    const e = einsatzBei(von);
    return { von, s: e >= 0 ? genau.get(e) : von * h };
  });
  const silben = teile.map((t, i) => {
    const danach = rand[i + 1] ?? { von: n, s: n * h }, xs = gesungen(t.a, t.b), kern = xs.length > 10 ? xs.slice(Math.floor(0.15 * xs.length), Math.ceil(0.9 * xs.length)) : xs;
    let bis = Math.min(t.b, danach.von);
    while (bis < danach.von && bis - t.b < AUSLAUT && klang[bis] > RUHE) bis += 1;
    return { von: rand[i].s, bis: Math.min(bis * h, danach.s), ton: median(kern), dauer: xs.length * h };
  });
  return { silben, gesprochen, stimmhaft: idx.length / n };
}

/** So weit rückt eine Zeile höchstens, damit sie in die Tonart passt (Halbtöne), und so fein wird gesucht. Jeder Halbton Weg kostet so viel wie
 * ein so großer Abstand von der Leiter: Passt es an zwei Stellen gleich gut, gewinnt die nähere. */
const WEIT = 6, FEIN = 0.05, WEG = 0.012;

/**
 * Die Töne der Silben als Noten: `{ toene, versatz }`. Erst rückt die ganze Zeile um `versatz` Halbtöne, dann jeder Ton auf seine Stufe: Wer 40
 * Cent zu tief singt oder in einer eigenen Tonart, behält seine Melodie. Ohne `tonart` nur auf Halbtöne, die Zeile rückt höchstens einen halben.
 */
export function toeneIn(silben, tonart) {
  const ziel = (t) => {
    const r = Math.round(t), u = tonart ? aufTonart(tonart, r) : r;
    if (u === r) return r;
    const o = 2 * r - u;
    return inTonart(tonart, o) && Math.abs(o - t) < Math.abs(u - t) ? o : u;
  };
  let best = { wert: Infinity, versatz: 0 };
  for (let i = 0; i <= Math.round((tonart ? WEIT : 0.5) / FEIN); i += 1) for (const v of i ? [i * FEIN, -i * FEIN] : [0]) {
    let fehler = 0, zeit = 0;
    for (const s of silben) { fehler += s.dauer * Math.min(0.6, Math.abs(s.ton + v - ziel(s.ton + v))); zeit += s.dauer; }
    const wert = fehler / Math.max(1e-9, zeit) + WEG * i * FEIN;
    if (wert < best.wert - 1e-9) best = { wert, versatz: v };
  }
  return { toene: silben.map((s) => Math.min(127, Math.max(0, ziel(s.ton + best.versatz)))), versatz: best.versatz };
}

/** Was vor der ersten Silbe liegt, bleibt bis zu dieser Länge im Fenster (Sekunden); mehr ist Stille oder Atem und fällt weg. */
const DAVOR_S = 0.06, VORLAUF_S = 0.005;
/** So viele Schnipsel fasst eine Aufnahme (`SCHNIPSEL_MAX`). */
const HOECHSTENS = 64;

/**
 * Die Silben (Sekunden der Datei) als Schnitt der Aufnahme: `{ ab, frames, grenzen, enden, silben }`. `ab` zählt in Frames der Datei, das
 * übrige ab dort; Schnipsel `i` ist die Silbe `i`. `m`: das Fenster davor.
 */
export function schnittAus(alle, m) {
  const ende = m.ab + m.frames, da = alle.filter((s) => s.bis * m.rate > m.ab && s.von * m.rate < ende).slice(0, HOECHSTENS);
  if (!da.length) return null;
  const erste = Math.round(da[0].von * m.rate), ab = erste - m.ab > DAVOR_S * m.rate ? Math.max(m.ab, Math.round(erste - VORLAUF_S * m.rate)) : m.ab;
  return { ab, frames: ende - ab, silben: da, grenzen: da.map((s, i) => (i ? Math.round(s.von * m.rate) - ab : 0)), enden: da.map((s) => Math.min(ende - ab, Math.round(s.bis * m.rate) - ab)) };
}
