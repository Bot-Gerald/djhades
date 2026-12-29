// Die Taktwelle: die gemessene Schwingung einer Spur über einen Schlag, einen halben oder einen ganzen Takt, fest am Raster.
//
//     const welle = erstelleTaktWelle(leinwand, {
//     lies: () => { const o = ort.aktuell(); return { laeuft: o.spielt && o.klingtTick !== null, tick: o.klingtTick, bpm }; },
//     farben: () => ({ welle: '#dedccb', alt: '#dedccb4d', jetzt: '#f0b040', gitter: '#ffffff1c' }),
//     spanneTicks: () => 3840,                       // 960 ein Schlag, 1920 ein halber, 3840 ein ganzer Takt
//     });
//     const ab = abonniere(quelle, (bild) => { if (welle.nimm(bild, performance.now())) wache(); }, { bilder: 60 });
//     // in der Zeichenschleife:  if (welle.male(jetzt)) wache();
//     // andere Spur:  welle.leere();       am Ende:  ab(); welle.weg();

import { groessenWaechter } from './dock-zug.js';
import { legeWort } from './leinwand-wort.js';

/** Ticks je Sekunde und Schlag je Minute: 960 je Viertel. */
const TICKS_JE_BPM_S = 960 / 60;
const BODEN = 10 ** (-48 / 20);
/** So viel der halben Höhe füllt der lauteste Moment. */
const FUELLT = 0.92;
/** Ab dieser Änderung folgt die Höhe: lauter sofort sichtbar, leiser erst deutlich. */
const LAUTER = 1.03, LEISER = 0.8, STEHT_AB = 0.005;
/** Zeitkonstanten der Höhe in Sekunden. */
const AUF_S = 0.07, AB_S = 0.7;
/** Die Lücke vor dem Strich in CSS-Pixeln. */
const LUECKE_PX = 7;
const STUFE_DB = 6, BLEIBT_DB = 8;
/** Schrift der Zahl, ihre Zeile, der Umriss und die Breite je Zeichen in CSS-Pixeln; auf schmaleren Feldern als `ZAHL_AB` steht
 *  keine: Dort läge sie mitten in der Welle, ohne Platz für ihre Einheit. Die Linien des Maßstabs bleiben. */
const ZAHL_PX = 10, ZEILE_PX = 12, UMRISS_PX = 2, ZEICHEN_PX = 5.8, ZAHL_AB = 120;
/** Höchstens so weit (Sekunden) bleibt die Schreibstelle hinter dem Strich, wenn Bilder zu spät kommen, und so schnell holt sie auf:
 *  ein Stocken von einer Zehntelsekunde in fünf Sekunden. Schneller zuckte der Rand der Welle bei jedem Nachzügler. */
const VERZUG_MAX_S = 0.12, AUFHOLEN = 0.02;
/** Ohne Transport läuft der Strich so weit hinter dem jüngsten Bild. */
const FREI_S = 0.03;
/** Kommt so lange gar nichts, misst niemand mehr. Auch in der Stille meldet sich die Engine jede halbe Sekunde. */
const TOT_NACH_MS = 1300;
/** Bis zu dieser Abweichung (Ticks) schließt ein Bild an das vorige an. */
const ANSCHLUSS = 60;
/** Bis hierher (Sekunden, höchstens ein knapper halber Durchlauf) zählt ein Rückstand als verspätet, darüber als Sprung. */
const NAH_S = 0.25;
/** Liegt die gehörte Stelle weiter hinter dem jüngsten Bild, passen beide nicht zusammen: Dann führt die Ankunft. */
const FREMD_S = 0.45;
/** Mehr Bilder warten nie auf die Schreibstelle. */
const SCHLANGE_MAX = 90;
/** Umlauf einer nie geschriebenen Spalte. */
const NIE = -9;

/** `x` in den Bereich von −n/2 bis n/2 gefaltet. */
export const falte = (x, n) => x - n * Math.round(x / n);
/** Wie weit es von `von` vorwärts bis zur Lage `auf` ist (unter n); ein Rückstand bis `nah` bleibt einer. */
export function vorwaerts(von, auf, n, nah) {
  const d = falte(auf - von, n);
  return d < -Math.min(nah, 0.45 * n) ? d + n : d;
}

/**
 * Die Spalten der Welle. Die Achse zählt Ticks und läuft über die Umläufe weiter: Umlauf `floor(tick / spanne)`.
 */
export function wellenspeicher(spalten, spanne) {
  const tal = new Float32Array(spalten), spitze = new Float32Array(spalten), lauf = new Int32Array(spalten).fill(NIE);
  const je = spanne / spalten;
  /** Die zuletzt berührte Spalte, falls die nächste Scheibe noch in sie fällt, und die jüngste Scheibe. */
  let rest = null, davor = null;
  function setze(k, t, s) {
    const c = ((k % spalten) + spalten) % spalten;
    tal[c] = t; spitze[c] = s; lauf[c] = Math.floor(k / spalten);
  }
  return {
    tal, spitze, lauf, je, spanne,
    /** Schreibt die Scheiben `ab` bis vor `bis` von `werte` (Tal, Spitze, …; mal `faktor`) auf die Strecke `von` bis `nach`. */
    lege(werte, faktor, ab, bis, von, nach) {
      const n = bis - ab, d = (nach - von) / n;
      if (!(n > 0) || !(d > 0)) return;
      const t = (i) => werte[2 * (ab + i)] * faktor, s = (i) => werte[2 * (ab + i) + 1] * faktor;
      const erste = Math.floor(von / je + 1e-7);
      let k = erste, u = 0, o = 0;
      for (; k * je < nach - 1e-7; k += 1) {
        const a = (k * je - von) / d, b = a + je / d;
        if (je >= d) {
          // Mehrere Scheiben je Spalte: ihr tiefster und ihr höchster Punkt. Eine am Rand zählt in beiden Spalten.
          const i0 = Math.min(n - 1, Math.max(0, Math.floor(a + 1e-6))), i1 = Math.min(n, Math.max(i0 + 1, Math.ceil(b - 1e-6)));
          u = Infinity; o = -Infinity;
          for (let i = i0; i < i1; i += 1) { u = Math.min(u, t(i)); o = Math.max(o, s(i)); }
          if (k === erste && rest?.k === k) { u = Math.min(u, rest.u); o = Math.max(o, rest.o); }
        } else {
          // Mehrere Spalten je Scheibe: dazwischen gerade verbunden, auch über die Bildgrenze.
          const m = (a + b) / 2 - 0.5, i = Math.floor(m), f = m - i, z = Math.min(n - 1, i + 1);
          const [u0, o0] = i < 0 ? (davor ?? [t(0), s(0)]) : [t(Math.min(n - 1, i)), s(Math.min(n - 1, i))];
          u = u0 + (t(z) - u0) * f; o = o0 + (s(z) - o0) * f;
        }
        setze(k, u, o);
      }
      rest = { k: k - 1, u, o };
      davor = [t(n - 1), s(n - 1)];
    },
    /** Stille auf der Strecke: eine flache Linie. */
    stille(von, nach) {
      for (let k = Math.floor(von / je + 1e-7); k * je < nach - 1e-7; k += 1) setze(k, 0, 0);
      rest = null; davor = [0, 0];
    },
    /** Nach einem Sprung schließt nichts mehr an. */
    trenne() { rest = null; davor = null; },
    /** Der lauteste Moment des Umlaufs `nr` und des vorigen. */
    hoechste(nr) {
      let m = 0;
      for (let c = 0; c < spalten; c += 1) if (lauf[c] === nr || lauf[c] === nr - 1) m = Math.max(m, spitze[c], -tal[c]);
      return m;
    },
  };
}

/** Nimmt die Welle auf eine andere Zahl von Spalten mit. */
export function umspannen(alt, spalten) {
  const neu = wellenspeicher(spalten, alt.spanne), r = alt.tal.length / spalten;
  for (let c = 0; c < spalten; c += 1) {
    const a = Math.floor(c * r), b = Math.max(a + 1, Math.floor((c + 1) * r));
    let u = Infinity, o = -Infinity;
    for (let i = a; i < b && i < alt.tal.length; i += 1) { u = Math.min(u, alt.tal[i]); o = Math.max(o, alt.spitze[i]); }
    neu.tal[c] = u; neu.spitze[c] = o; neu.lauf[c] = alt.lauf[Math.min(alt.lauf.length - 1, a)];
  }
  return neu;
}

/** Ein Schritt der Höhe (der Pegel, der das Feld füllt; 0: noch nichts gehört) auf den lautesten Moment `laut` zu. Kleine
 * Änderungen und Stille lassen sie stehen. */
export function hoeheNach(stand, laut, dt) {
  if (laut < BODEN) return stand.gleitet ? { wert: stand.wert, gleitet: false } : stand;
  if (stand.wert === 0) return { wert: laut, gleitet: false };
  const v = laut / stand.wert;
  if (stand.gleitet && Math.abs(v - 1) < STEHT_AB) return { wert: laut, gleitet: false };
  if (!stand.gleitet && v < LAUTER && v > LEISER) return stand;
  return { wert: stand.wert * v ** (1 - Math.exp(-Math.max(0, dt) / (v > 1 ? AUF_S : AB_S))), gleitet: true };
}

/** Die Stufe des Maßstabs in dBFS, wenn `hoeheDb` das Feld füllt; `davor`: die bisherige. */
export function massstab(hoeheDb, davor = null) {
  if (davor !== null && davor <= hoeheDb && davor > hoeheDb - BLEIBT_DB) return davor;
  return Math.min(0, STUFE_DB * Math.floor(hoeheDb / STUFE_DB + 1e-6));
}

/**
 * @param {HTMLCanvasElement} leinwand ihre CSS-Größe kommt aus dem Stilblatt
 * @param {object} o
 * @param {() => { laeuft: boolean, tick: number|null, bpm: number }} o.lies der Transport, wie man ihn jetzt hört
 * @param {() => { welle: string, alt: string, jetzt: string, gitter: string, zahl?: string, grund?: string }} o.farben CSS-Farben;
 *   der Aufrufer merkt sie sich. Mit `zahl` steht der Maßstab da.
 * @param {() => number} o.spanneTicks so viele Ticks zeigt die ganze Breite
 */
export function erstelleTaktWelle(leinwand, { lies, farben, spanneTicks }) {
  const g = leinwand.getContext('2d');
  let b = 0, h = 0, dpr = 1, spanne = 0, sp = null;
  /** Auf der Achse: die Schreibstelle, das Ende des letzten Bildes (was dazwischen liegt, wartet in der Schlange) und der Strich. */
  let kopf = 0, ende = 0, schlange = [], linie = 0;
  let frischAb = Infinity, frischBis = -Infinity;
  /** `bildBei`: seine Ankunft. */
  let still = false, stillAb = 0, bildBei = -Infinity, takt = 1 / 60, nummer = 0;
  /** `uhr`: wo das Ende der Bilder ist, wenn man der Ankunft statt dem Transport folgt. */
  let verzug = 0, uhr = null, gemaltBei = 0, hoehe = { wert: 0, gleitet: false };
  /** Was auf der Leinwand steht: Spalte und Umlauf des Strichs, Farben, Höhe, ob sie lebt. `null`: alles neu. */
  let steht = null;
  /** Die Stufe des Maßstabs in dBFS, oder `null`. */
  let mass = null;

  function leere() {
    sp = b > 1 && spanne > 0 ? wellenspeicher(b, spanne) : null;
    // Der erste Umlauf ist die Eins: Was knapp davor liegt, gehört zur Null und nicht zu „nie“.
    kopf = ende = stillAb = linie = spanne; schlange = []; frischAb = Infinity; frischBis = -Infinity; still = false; bildBei = -Infinity; verzug = 0; uhr = null;
    hoehe = { wert: 0, gleitet: false }; steht = null; mass = null;
  }
  const messer = typeof ResizeObserver === 'function' ? groessenWaechter((liste) => {
    const e = liste[liste.length - 1], r = e.contentRect, geraet = e.devicePixelContentBoxSize?.[0];
    dpr = globalThis.devicePixelRatio || 1;
    miss(geraet ? geraet.inlineSize : Math.round(r.width * dpr), geraet ? geraet.blockSize : Math.round(r.height * dpr));
  }) : null;
  try { messer?.observe(leinwand, { box: 'device-pixel-content-box' }); } catch { messer?.observe(leinwand); }
  function miss(breite, hoch) {
    if (breite === b && hoch === h) return;
    b = breite; h = hoch;
    if (b < 2 || h < 2) { sp = null; return; }
    leinwand.width = b; leinwand.height = h;
    if (spanne > 0) sp = sp ? umspannen(sp, b) : wellenspeicher(b, spanne);
    steht = null;
  }
  /** Andere Spanne, andere Achse: Die Welle beginnt neu, ihre Höhe bleibt. */
  function pruefeSpanne() {
    const n = spanneTicks();
    if (!(n > 0) || n === spanne) return;
    const alt = hoehe;
    spanne = n; leere(); hoehe = alt;
  }

  /** Nimmt ein Bild aus `abonniere`. `true`: Danach ist etwas zu malen. */
  function nimm(bild, zeitMs) {
    pruefeSpanne();
    if (!bild || bild.absage || !(spanne > 0)) return false;
    const l = lies(), hatTick = Number.isFinite(bild.tick), laeuft = hatTick || (l.laeuft && Number.isFinite(l.tick));
    const neu = zeitMs - bildBei > TOT_NACH_MS;
    if (neu) { schlange = []; ende = kopf; uhr = null; sp?.trenne(); }
    if (!neu && !still && bild.nummer === nummer + 1) takt += (Math.min(0.07, Math.max(0.015, (zeitMs - bildBei) / 1000)) - takt) * 0.05;
    nummer = bild.nummer;
    bildBei = zeitMs;
    if (!bild.da) {
      if (!still) { still = true; stillAb = ende; }
      return laeuft || schlange.length > 0 || steht?.lebt === true;
    }
    // Eine leere Hülle deckt keine Zeit ab: Eben erst gewählt, das nächste Bild trägt etwas.
    if (bild.huelleS === 0) return false;
    const jeS = TICKS_JE_BPM_S * (bild.bpm > 0 ? bild.bpm : l.bpm > 0 ? l.bpm : 120), anfang = still || neu;
    // Nach einer Pause deckt die erste Hülle eine Fünfzehntelsekunde.
    const d = jeS * (bild.huelleS > 0 ? bild.huelleS : anfang ? 1 / 15 : takt);
    if (anfang) {
      still = false; uhr = null;
      ende = Math.max(ende, kopf);
      // Vorhören: Ein neuer Ton ohne Transport beginnt am linken Rand.
      if (laeuft) ende -= d; else kopf = ende = Math.ceil(ende / spanne) * spanne;
    }
    let von = ende, bis = ende + d;
    if (laeuft) {
      const f = vorwaerts(bis, hatTick ? bild.tick : l.tick, spanne, NAH_S * jeS);
      if (Math.abs(f) <= ANSCHLUSS && !anfang) bis += hatTick ? f : f * 0.05;
      else { bis += f; von = bis - d; schlange.push({ trenne: true, von }); }
    }
    if (bis <= von) return false;
    const werte = bild.huelleFein ?? bild.huelle, faktor = bild.huelleFein ? 1 : 1 / 127, n = werte.length / 2;
    let laut = 0;
    for (const w of werte) laut = Math.max(laut, Math.abs(w));
    schlange.push({ werte, faktor, laut: laut * faktor, i: 0, n, von, d: (bis - von) / n });
    ende = bis;
    if (schlange.length > SCHLANGE_MAX) { schlange.splice(0, schlange.length - SCHLANGE_MAX); sp?.trenne(); }
    const v = ende - jeS * zeitMs / 1000;
    uhr = { jeS, v: uhr?.jeS === jeS && Math.abs(v - uhr.v) < NAH_S * jeS ? Math.max(uhr.v - 0.02 * d, v) : v };
    return true;
  }

  /** Rückt Schreibstelle und Strich auf ihre Lage zur Zeit `zeitMs`. `true`: Es klingt oder der Transport läuft. */
  function rueckeVor(zeitMs, dt) {
    const l = lies(), laeuft = l.laeuft && Number.isFinite(l.tick);
    if (zeitMs - bildBei > TOT_NACH_MS || (still && !laeuft && !uhr)) return false;
    const jeS = TICKS_JE_BPM_S * (l.bpm > 0 ? l.bpm : 120), nachUhr = () => (uhr ? uhr.jeS * (zeitMs / 1000 - FREI_S) + uhr.v : kopf);
    let neu = kopf, fremd = false;
    if (laeuft) {
      verzug = Math.max(0, verzug - AUFHOLEN * dt);
      neu += Math.max(0, vorwaerts(kopf, l.tick - verzug * jeS, spanne, NAH_S * jeS));
      if (!still) {
        // Beide Achsen im selben Umlauf: Geschrieben wird höchstens einen Durchlauf hinter dem letzten Bild.
        if (ende - neu > spanne) neu += Math.floor((ende - neu) / spanne) * spanne;
        if (ende - neu > FREMD_S * jeS) { fremd = true; neu = Math.max(kopf, nachUhr()); }
        if (neu > ende) {
          const fehlt = (neu - ende) / jeS;
          if (fehlt < VERZUG_MAX_S) verzug = Math.min(VERZUG_MAX_S, verzug + fehlt);
          neu = Math.max(kopf, ende);
        }
      } else if (neu - kopf > NAH_S * jeS) { schreibeBis(ende); sp?.trenne(); stillAb = neu; }
    } else {
      neu = Math.min(Math.max(kopf, nachUhr()), Math.max(kopf, ende));
      if (still && neu >= ende) { schreibeBis(ende); kopf = linie = neu; uhr = null; return false; }
    }
    schreibeBis(neu);
    kopf = neu;
    linie = laeuft && !fremd ? neu + Math.max(0, vorwaerts(neu, l.tick, spanne, NAH_S * jeS)) : neu;
    return true;
  }
  const geschrieben = (von, bis) => { frischAb = Math.min(frischAb, von); frischBis = Math.max(frischBis, bis); };
  /** Schreibt aus der Schlange, was bis `bis` erklungen ist, danach Stille, wo Stille gemessen ist. */
  function schreibeBis(bis) {
    if (!sp) { schlange = []; return; }
    while (schlange.length) {
      const e = schlange[0];
      if (e.von >= bis) return;
      if (e.trenne) { sp.trenne(); schlange.shift(); continue; }
      const n = Math.min(e.n, Math.floor((bis - e.von) / e.d + 1e-6)), ab = e.von + e.i * e.d;
      if (n > e.i) {
        sp.lege(e.werte, e.faktor, e.i, n, ab, e.von + n * e.d);
        geschrieben(ab, e.von + n * e.d);
        e.i = n;
      }
      if (e.i < e.n) return;
      schlange.shift();
    }
    if (still && bis > stillAb) { sp.stille(stillAb, bis); geschrieben(stillAb, bis); stillAb = bis; }
  }

  // ── Malen ─────────────────────────────────────────────────────────────────
  const strich = () => Math.max(1, Math.round(dpr)), luecke = () => Math.max(2, Math.round(LUECKE_PX * dpr));
  /** Leerer Grund mit Raster: die Mittellinie und drei Striche, die die Breite vierteln. */
  function grund(von, n, f) {
    g.clearRect(von, 0, n, h);
    g.fillStyle = f.gitter;
    const s = strich();
    g.fillRect(von, Math.round((h - s) / 2), n, s);
    for (let i = 1; i < 4; i += 1) { const x = Math.round(b * i / 4); if (x >= von && x < von + n) g.fillRect(x, 0, Math.min(s, von + n - x), h); }
    if (mass !== null) for (const seite of [-1, 1]) g.fillRect(von, Math.round(h / 2 + seite * weitVon(mass) - s / 2), n, s);
  }
  /** So weit über der Mitte steht ein Ausschlag von `db` dBFS. */
  const weitVon = (db) => h / 2 * FUELLT * 10 ** (db / 20) / Math.max(BODEN, hoehe.wert);
  /** Die Zahl am Maßstab, links auf der oberen Linie, soweit sie in die Spalten ab `von` fällt. Um die Buchstaben steht nur ein
   *  Umriss in der Farbe des Grunds: Ein Kasten schnitte die Welle dahinter flach ab, und sie sähe übersteuert aus. */
  function zahl(von, n, f) {
    if (mass === null || b < ZAHL_AB * dpr) return;
    const text = `${mass < 0 ? '−' : ''}${-mass || 0} dB`, breit = Math.round((text.length * ZEICHEN_PX + 5 + UMRISS_PX) * dpr);
    const hoch = Math.round(ZEILE_PX * dpr), weit = weitVon(mass), oben = Math.max(0, Math.round(h / 2 - weit - hoch / 2));
    if (von >= breit || oben + hoch > h / 2) return;
    g.save();
    g.beginPath();
    g.rect(von, 0, n, h);
    g.clip();
    legeWort(g, `${ZAHL_PX * dpr}px "Bahnschrift", "Segoe UI", system-ui, sans-serif`, text, Math.round(2 * dpr), oben + Math.round(0.5 * hoch + 0.35 * ZAHL_PX * dpr), f.zahl, 'left', 'alphabetic',
      { farbe: f.grund, breit: UMRISS_PX * dpr });
    g.restore();
  }
  /** Die Spalten `von` bis vor `bis`, die zum Umlauf `nr` gehören. Nachbarn berühren sich, sonst zerfiele eine Flanke. */
  function wellen(von, bis, nr, farbe) {
    const { tal, spitze, lauf } = sp, mitte = h / 2, hoch = mitte * FUELLT / Math.max(BODEN, hoehe.wert), dick = Math.max(1, dpr);
    g.fillStyle = farbe;
    for (let c = von; c < bis; c += 1) {
      if (lauf[c] !== nr) continue;
      let u = tal[c], o = spitze[c];
      if (c > 0 && lauf[c - 1] === nr) { u = Math.min(u, spitze[c - 1]); o = Math.max(o, tal[c - 1]); }
      const y1 = Math.max(0, mitte - o * hoch), y2 = Math.min(h, mitte - u * hoch), hh = Math.max(dick, y2 - y1);
      g.fillRect(c, hh > y2 - y1 ? (y1 + y2 - hh) / 2 : y1, 1, hh);
    }
  }
  /** Die Spalten `von` bis vor `bis`, wie sie zum Strich in Spalte `spalte` des Umlaufs `nr` gehören. */
  function bereich(von, bis, spalte, nr, lebt, f) {
    const frei = spalte + luecke();
    grund(von, bis - von, f);
    if (lebt) { wellen(von, Math.min(bis, spalte), nr, f.welle); wellen(Math.max(von, frei), bis, nr - 1, f.alt); }
    else for (const u of [nr - 1, nr]) wellen(von, bis, u, f.alt);
    zahl(von, bis - von, f);
  }
  function male(zeitMs) {
    pruefeSpanne();
    const dt = Math.min(0.1, Math.max(0, (zeitMs - gemaltBei) / 1000));
    gemaltBei = zeitMs;
    if (!sp || !(spanne > 0)) return false;
    const lebt = rueckeVor(zeitMs, dt), f = farben();
    const spalte = Math.min(b - 1, Math.floor((linie % spanne) / sp.je)), nr = Math.floor(linie / spanne);
    hoehe = hoeheNach(hoehe, schlange.reduce((m, e) => Math.max(m, e.laut ?? 0), sp.hoechste(nr)), dt);
    mass = f.zahl && hoehe.wert > BODEN ? massstab(20 * Math.log10(hoehe.wert), mass) : null;
    const farbe = `${f.welle}|${f.alt}|${f.jetzt}|${f.gitter}|${f.zahl}|${mass}`;
    const gleich = steht && steht.farbe === farbe && steht.hoehe === hoehe.wert && steht.lebt === lebt && steht.nr === nr;
    if (gleich && frischBis <= frischAb && (!lebt || spalte === steht.spalte)) return lebt || hoehe.gleitet;
    if (gleich) {
      // Neu sind die eben geschriebenen Spalten, gleich nach dem Umbruch auch noch welche des vorigen Umlaufs, und der Weg des Strichs.
      const teile = lebt ? [[Math.min(spalte, steht.spalte), Math.min(b, Math.max(spalte, steht.spalte) + luecke())]] : [];
      for (const u of [nr - 1, nr]) {
        const von = Math.max(0, Math.floor((frischAb - u * spanne) / sp.je + 1e-7)), bis = Math.min(b, Math.ceil((frischBis - u * spanne) / sp.je));
        if (bis > von) teile.push([von, bis]);
      }
      teile.sort((x, y) => x[0] - y[0]);
      for (let i = 0; i < teile.length; i += 1) {
        const [von] = teile[i];
        let bis = teile[i][1];
        while (teile[i + 1]?.[0] <= bis) { i += 1; bis = Math.max(bis, teile[i][1]); }
        bereich(von, bis, spalte, nr, lebt, f);
      }
    } else bereich(0, b, spalte, nr, lebt, f);
    frischAb = Infinity; frischBis = -Infinity;
    if (lebt) { g.fillStyle = f.jetzt; g.fillRect(spalte, 0, strich(), h); }
    steht = { spalte, nr, farbe, hoehe: hoehe.wert, lebt };
    return lebt || hoehe.gleitet;
  }

  return {
    nimm,
    male,
    leere() { leere(); if (b > 1 && h > 1) grund(0, b, farben()); },
    /** Der Pegel, der das Feld füllt, in dBFS: für eine Beschriftung. */
    hoeheDb: () => (hoehe.wert > BODEN ? 20 * Math.log10(hoehe.wert) : null),
    weg() { messer?.disconnect(); sp = null; schlange = []; },
  };
}
