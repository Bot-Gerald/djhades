/**
 * Alle Streifen liegen auf einer Höhe und haben dieselbe Skala: Von links nach rechts gelesen ist es der Weg des Klangs.
 *
 * Knochen ist der Klang, Blau ist, was der Effekt tut. Die helle Linie ist, was herauskommt, die matte, was hineinging.
 */
import { KOERPER, TAT, WEG, balken, fuelle } from './satte-flaechen.js';
import { legeWort } from './leinwand-wort.js';
import { SCHRIFT, flaeche, grund, klemme, senkrecht, tinte } from './seq-mixer-bilder.js';

/** Ein Takt hat so viele Plätze: Bei 140 BPM ist einer 18 ms lang, ein Messbild deckt 17. */
export const PLAETZE = 96;
const JE_SCHLAG = PLAETZE / 4, TICKS = 960 / JE_SCHLAG;
/** Weiter als einen halben Schlag schließt kein Messbild an das vorige an: Dann ist der Plan gesprungen. */
const ANSCHLUSS = JE_SCHLAG / 2;
/** So viele Dezibel zeigt ein Streifen; tiefer als `LEISESTE` rückt sein oberes Ende nie, sonst füllte ein Rauschen das Bild. */
const WEITE_DB = 40, LEISESTE = -39;
const db = x => 20 * Math.log10(Math.max(1e-6, x)), rest = k => ((k % PLAETZE) + PLAETZE) % PLAETZE;

/** Die Zeit aller Streifen einer Kette, in Plätzen. */
export function wegzeit() {
  let ende = null, versatz = 0;
  const vorn = k => PLAETZE * Math.ceil(k / PLAETZE);
  return {
    /**
     * Welche Plätze dieses Messbild deckt, als `[erster, letzter]`. `tick`: sein Ende im Plan; NaN, solange keiner läuft. Dann läuft die
     * Zeit mit `dauerS` frei weiter, und ein Ton nach einer Pause (`neu`) beginnt links.
     */
    nimm(tick, dauerS, bpm, neu = false) {
      const dauer = klemme(dauerS * bpm / 60 * JE_SCHLAG, 0.2, ANSCHLUSS), plan = Number.isFinite(tick), davor = ende ?? 0;
      let bis = plan ? tick / TICKS + versatz : (neu || ende === null ? vorn(davor) : davor) + dauer;
      if (bis < davor) { const mehr = vorn(davor - bis); versatz += mehr; bis += mehr; }
      const von = plan && ende !== null && bis > davor && bis - davor < ANSCHLUSS ? davor : bis - dauer;
      ende = bis;
      return [Math.floor(von), Math.floor(bis)];
    },
  };
}

/** Was an einem Effekt gemessen ist: je Platz die Spitze davor und dahinter, linear, und in welchem Takt sie dort hinkam. */
export function wegspeicher() {
  const vor = new Float32Array(PLAETZE).fill(NaN), nach = new Float32Array(PLAETZE).fill(NaN), takt = new Int32Array(PLAETZE);
  return {
    vor, nach, stand: 0,
    schreibe(von, bis, v, n) {
      for (let k = von; k <= bis; k++) {
        const i = rest(k), t = Math.floor(k / PLAETZE), weiter = takt[i] === t && vor[i] === vor[i];
        // Zwei Messbilder teilen sich einen Platz: Die höhere Spitze zählt.
        vor[i] = weiter ? Math.max(vor[i], v) : v; nach[i] = weiter ? Math.max(nach[i], n) : n; takt[i] = t;
      }
      this.stand++;
    },
    /** Die lauteste Spitze im Streifen; 0, solange nichts gemessen ist. */
    spitze() { let s = 0; for (let i = 0; i < PLAETZE; i++) { if (vor[i] > s) s = vor[i]; if (nach[i] > s) s = nach[i]; } return s; },
    /** Um so viele Dezibel ist es über den ganzen Takt dahinter lauter als davor. */
    unterschied() {
      let v = 0, n = 0; for (let i = 0; i < PLAETZE; i++) if (vor[i] === vor[i]) { v += vor[i] ** 2; n += nach[i] ** 2; }
      return v > 1e-8 ? 10 * Math.log10(Math.max(1e-12, n) / v) : null;
    },
  };
}
/** Das obere Ende der Skala in dBFS, in Schritten von drei: hinauf sofort, hinab erst, wenn sechs Dezibel leer stünden. */
export function wegSkala(alt, spitze) {
  if (!(spitze > 0)) return alt ?? LEISESTE + 24;
  const soll = Math.max(LEISESTE, 3 * Math.ceil((db(spitze) + 1) / 3));
  return alt === null || soll > alt || soll <= alt - 6 ? soll : alt;
}
/** Wie hoch ein Pegel im Streifen steht, 0 bis 1. */
export const wegHoehe = (pegel, oben) => klemme((db(pegel) - oben) / WEITE_DB + 1);

/** So breit ist das Feld der Zahl, in Bildpunkten. */
const ZAHL_PX = 58;
/** So viele Plätze vor dem Strich sind leer. */
const LUECKE = 3;
/** Der vorige Durchlauf tritt zurück, bis der Strich über ihn geht. */
const VORIGER = 0.8;
const satz = d => `${Math.abs(d) < 0.05 ? '' : d > 0 ? '+' : '−'}${Math.abs(d).toFixed(1).replace('.', ',')} dB`;

/**
 * Zeichnet einen Streifen. `s` ist sein Speicher (`wegspeicher`); er kann älter sein als die Leinwand. `anteil`: Dahinter steht nicht,
 * was herauskommt, sondern ein Teil des Ganzen (ein Rückweg im Stück).
 */
export function wegBild(canvas, s, {anteil = false, leer = false} = {}) {
  const f = flaeche(canvas);
  /** Was auf der Leinwand steht: Strich, Skala, Farben und Zahl. `null`: alles neu. */
  let steht = null, zahl = null, zahlPlatz = -1;
  /** Die Plätze `von` bis `bis`, soweit gemessen, mit der Deckung `kraft`. */
  function teil(t, von, bis, oben, kraft) {
    const {ctx, b, h} = f, x = i => i * b / PLAETZE, y = v => h - 1 - wegHoehe(v, oben) * (h - 3);
    for (let a = Math.max(0, von); a <= bis; a++) {
      if (s.vor[a] !== s.vor[a]) continue;
      let e = a; while (e < bis && s.vor[e + 1] === s.vor[e + 1]) e++;
      const V = i => y(s.vor[i]), N = i => y(s.nach[i]);
      // Ein Punkt je Platz, in seiner Mitte; an den Enden reicht die Form bis an den Rand ihres Platzes.
      const hin = w => { ctx.beginPath(); ctx.moveTo(x(a), w(a)); for (let i = a; i <= e; i++) ctx.lineTo(x(i + 0.5), w(i)); ctx.lineTo(x(e + 1), w(e)); };
      const flaecheBis = (w, farbe, deckung) => { ctx.lineTo(x(e + 1), w(e)); for (let i = e; i >= a; i--) ctx.lineTo(x(i + 0.5), w(i)); ctx.lineTo(x(a), w(a)); fuelle(ctx, farbe, deckung * kraft); };
      const zug = (w, breit, deckung, farbe = t.mess) => { hin(w); ctx.globalAlpha = deckung * kraft; ctx.strokeStyle = farbe; ctx.lineWidth = breit; ctx.lineJoin = 'round'; ctx.stroke(); ctx.globalAlpha = 1; };
      if (anteil) {
        hin(V); flaecheBis(() => h, t.mess, KOERPER); hin(N); flaecheBis(() => h, t.linie, TAT + 0.15); zug(V, 1, 0.8); zug(N, 1.5, 1, t.linie);
      } else {
        hin(i => Math.max(V(i), N(i))); flaecheBis(() => h, t.mess, KOERPER);
        hin(i => Math.min(V(i), N(i))); flaecheBis(V, t.linie, TAT + 0.15);
        hin(V); flaecheBis(i => Math.max(V(i), N(i)), t.linie, WEG);
        zug(V, 1, 0.45); zug(N, 1.5, 1);
      }
      a = e;
    }
  }
  /** Malt die Spalten von `x0` bis `x1` neu, auf ganzen Gerätepixeln; `von` und `bis` sind die Plätze, die dort hineinreichen. */
  function bereich(t, x0, x1, von, bis, kopf, oben) {
    const {ctx, b, h, d} = f, l = Math.max(0, Math.floor(x0 * d) / d), r = Math.min(b, Math.ceil(x1 * d) / d); if (r <= l) return;
    ctx.save(); ctx.beginPath(); ctx.rect(l, 0, r - l, h); ctx.clip();
    ctx.globalAlpha = 1; ctx.fillStyle = t.glas; ctx.fillRect(l, 0, r - l, h);
    for (let i = 1; i < 4; i++) senkrecht(ctx, i * b / 4, 0, h, t.fein);
    if (kopf === null) teil(t, von, bis, oben, VORIGER);
    else {
      const k = rest(kopf); teil(t, von, Math.min(bis, k), oben, 1); if (k + LUECKE <= bis) teil(t, Math.max(von, k + LUECKE), bis, oben, VORIGER);
      ctx.fillStyle = t.jetzt; balken(ctx, Math.min(b - 1.5, (k + 1) * b / PLAETZE), 0, 1.5, h);
    }
    // Die Kante läuft fast immer oben; unter ihr liest man die Zahl, im Mixer in der Mitte: Dort liegt unten der Rückweg.
    if (zahl !== null && zahl > -WEITE_DB && b >= 90) legeWort(ctx, SCHRIFT, satz(zahl), b - 5, anteil ? h / 2 + 2 : h - 6, Math.abs(zahl) < 0.05 ? t.zahl : t.mess, 'right', 'alphabetic', {farbe: t.glas, breit: 2});
    ctx.restore();
  }
  return {
    s,
    /**
     * `kopf`: der Platz, an dem gerade gemessen wird, `null` im Stand. `oben`: das Ende der Skala. Im Lauf malt er nur die Spalten vom
     * vorigen Strich bis hinter den neuen; alles andere steht schon da.
     */
    zeichne(kopf, oben) {
      if (!f.messen()) return;
      const t = tinte(canvas), {b} = f;
      if (!f.neu && steht && steht.kopf === kopf && steht.stand === s.stand && steht.oben === oben && steht.thema === t.thema) return;
      if (!s.stand) { const {ctx, h} = f; grund(f, t); for (let i = 1; i < 4; i++) senkrecht(ctx, i * b / 4, 0, h, t.fein); if (leer) legeWort(ctx, SCHRIFT, 'misst, sobald es läuft', b / 2, h / 2 + 4, t.zahl, 'center', 'alphabetic'); }
      else {
        // Die Zahl wechselt höchstens einmal je Schlag: Sonst liest man sie nicht.
        const platz = kopf === null ? -1 : Math.floor(kopf / JE_SCHLAG), alt = zahl; if (platz !== zahlPlatz || zahl === null) { zahlPlatz = platz; zahl = s.unterschied(); }
        const weiter = !f.neu && steht?.stand > 0 && steht.oben === oben && steht.thema === t.thema && kopf !== null && steht.kopf !== null && kopf >= steht.kopf && kopf - steht.kopf < PLAETZE / 2 && rest(kopf) >= rest(steht.kopf);
        if (!weiter) bereich(t, 0, b, 0, PLAETZE - 1, kopf, oben);
        else {
          const je = b / PLAETZE, von = rest(steht.kopf), bis = rest(kopf);
          bereich(t, (von - 1) * je - 1, (bis + LUECKE + 2) * je + 2, von - 3, Math.min(PLAETZE - 1, bis + LUECKE + 4), kopf, oben);
          if (zahl !== alt) bereich(t, b - ZAHL_PX, b, Math.floor((b - ZAHL_PX) / je) - 2, PLAETZE - 1, kopf, oben);
        }
      }
      f.neu = false; steht = {kopf, oben, stand: s.stand, thema: t.thema};
    },
  };
}
