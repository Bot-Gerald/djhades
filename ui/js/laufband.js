// Das Laufband: zwei Takte stehen fest, der Abspielkopf läuft darüber und schreibt, was die Summe gerade tut.
//
// Jede Spalte ist die Welle selbst: Tal und Spitze ihrer Zeitscheiben (`huelle` in `abgriff.js`, 32 je Bild, ohne Lücke aneinander).
import { BAENDER, HUELLE, abonniere } from './abgriff.js';
import { laeufer, wortstapel } from './leichte-anzeige.js';

const PPQ = 960;
const SCHLAEGE = 8;
/** Breite des Spalts vor dem Kopf, als Anteil des Bandes. */
const SPALT = 0.018;
/** Ab diesem Anteil vorwärts ist es ein kleiner Schritt zurück. */
const RUCK = 31 / 32;
/** Die Zeile der Schlagzahlen über der Welle in CSS-Pixeln, im Stylesheet `--band-zeile`. */
const ZEILE_PX = 17;
/** Die Stufen des Maßstabs in dBFS, die lauteste zuerst; die Vorgabe gilt bis zur ersten gemessenen Eins. */
const STUFEN = [0, -6, -12, -18], VORGABE = -12;
/** So viel der halben Höhe füllt eine Welle, die genau so laut ist wie ihre Stufe. Dort liegen die Linien im Stylesheet. */
const FUELLT = 0.92;
const linear = (db) => 10 ** (db / 20);
/** Leiser ist Stille: Sie sagt nichts über den Maßstab. */
const BODEN = linear(-48);
/** So hell steht der vorige Durchlauf, und so stark liegt die Farbe der Hand unter der Welle, in Prozent. */
const VORIGER = 58, HAND = 12, HAND_VORIGER = 7;
/** So viele Spalten hat die Mitschrift, bevor es eine Leinwand gibt. */
const SPALTEN = 1536;
/** Lage einer Grenzfrequenz unter den 160 logarithmischen Bändern von 20 Hz bis 20 kHz. */
const bandBei = (hz) => Math.round(Math.log(hz / 20) / Math.log(1000) * BAENDER);
const TIEF = bandBei(180), HOCH = bandBei(2500);
/** Höhen tragen von Natur aus weniger Energie; mit diesen Gewichten füllen alle drei Töne das Bild. */
const GEWICHT = [1, 1.8, 4.5];
/** Leistung zu jedem Byte des Spektrums: 0 = −96 dBFS, 255 = 0 dBFS. */
const LEISTUNG = Float32Array.from({ length: 256 }, (_, v) => (v ? 10 ** ((v / 255 * 96 - 96) / 10) : 0));

/** Wie weit die Mitten und wie weit die Höhen von innen reichen, 0 bis 1. */
export function toene(spektrum) {
  let t = 0, m = 0, h = 0;
  for (let i = 0; i < BAENDER; i += 1) {
    const l = LEISTUNG[spektrum[i]];
    if (i < TIEF) t += l; else if (i < HOCH) m += l; else h += l;
  }
  t = Math.sqrt(t) * GEWICHT[0]; m = Math.sqrt(m) * GEWICHT[1]; h = Math.sqrt(h) * GEWICHT[2];
  const summe = t + m + h;
  return summe > 0 ? [(m + h) / summe, h / summe] : [0, 0];
}

/** Die Stufe zum lautesten Moment `spitze` (linear): die leiseste, in die er passt. Die bisherige bleibt, solange er noch ins Glas
 *  passt, sonst wechselte sie bei einem Pegel genau auf der Grenze in jedem Takt. */
export function stufeNach(stufe, spitze) {
  if (!(spitze >= BODEN)) return stufe;
  const passt = STUFEN.findLast((s) => spitze <= linear(s)) ?? STUFEN[0];
  return passt > stufe && spitze * FUELLT <= linear(stufe) ? stufe : passt;
}

/** Die Lage auf dem Band (0 bis 1) zur klingenden Stelle `tick`, `davor` die bisherige oder `null`; klingt nichts, gibt es keine.
 *  Ein Muster aus einem oder drei Takten springt beim Wiederholen um einen Takt: Es geht in der anderen Hälfte weiter, sonst
 *  bliebe sie leer. */
export function lageNach(davor, tick) {
  if (!Number.isFinite(tick)) return null;
  const roh = tick / PPQ / SCHLAEGE;
  if (!davor) return { lage: roh % 1, versatz: 0 };
  const weg = roh + davor.versatz - davor.lage;
  const versatz = Math.abs(weg - Math.round(weg)) > 0.25 ? 0.5 - davor.versatz : davor.versatz;
  return { lage: (roh + versatz) % 1, versatz };
}

const neueSpalten = (n) => ({
  n, tal: new Float32Array(n), spitze: new Float32Array(n), mitten: new Float32Array(n), hoehen: new Float32Array(n),
  hand: new Uint8Array(n), lauf: new Uint8Array(n),
});
/** Nimmt die Spalten auf eine andere Breite mit. */
function umspannen(alt, n) {
  const neu = neueSpalten(n), r = alt.n / n;
  for (let x = 0; x < n; x += 1) {
    const a = Math.min(alt.n - 1, Math.floor(x * r)), z = Math.min(alt.n, Math.max(a + 1, Math.floor((x + 1) * r)));
    let u = Infinity, o = -Infinity;
    for (let i = a; i < z; i += 1) { u = Math.min(u, alt.tal[i]); o = Math.max(o, alt.spitze[i]); }
    neu.tal[x] = u; neu.spitze[x] = o;
    for (const feld of ['mitten', 'hoehen', 'hand', 'lauf']) neu[feld][x] = alt[feld][a];
  }
  return neu;
}

/**
 * Das Band ohne Seite: nimmt Messungen, hält die Spalten und malt sie.
 * @param {CanvasRenderingContext2D} stift
 * @param {() => { neu: string[], alt: string[], hand: string, handAlt: string }} farben je drei Töne: Bass, Mitten, Höhen
 */
export function erstelleBandbild(stift, farben) {
  let b = SPALTEN, h = 0, oben = 0, sp = neueSpalten(b), stufe = VORGABE, ganz = false;
  /** Zeitscheiben, die noch auf ihre Spalte warten: Tal, Spitze, Tal, Spitze … in ±1, und ihre Breite auf dem Band. */
  let vorrat = [], vorratBreit = 0;
  /** Das Ende der letzten Messung. */
  let letzt = null, pause = false, sprung = false;

  /** Breite des Spalts in Spalten. Er wird nur nicht gemalt: Was dort steht, zeigt sich wieder, wenn der Kopf ohne Messung vorbei ist. */
  const spalt = () => Math.round(SPALT * b);
  /** Malt `n` Spalten ab `von`, über den rechten Rand hinaus vorn weiter. */
  function male(von = 0, n = b) {
    if (!n || !h) return;
    if (von + n > b) { male(0, von + n - b); n = b - von; }
    const f = farben(), { tal, spitze, hand } = sp, bis = von + n, lauf = sp.lauf.slice();
    if (letzt) for (let c = spalt() - 1; c >= 0; c -= 1) lauf[(letzt.x + c) % b] = 0;
    const mitte = (oben + h) / 2, hoch = (h - oben) / 2 * FUELLT / linear(stufe);
    stift.clearRect(von, 0, n, h);
    for (const [nr, ton, grund] of [[2, f.alt, f.handAlt], [1, f.neu, f.hand]]) {
      stift.fillStyle = grund;
      for (let x = von; x < bis; x += 1) if (hand[x] && lauf[x] === nr) stift.fillRect(x, 0, 1, h);
      for (const [i, teil] of [null, sp.mitten, sp.hoehen].entries()) {
        stift.fillStyle = ton[i];
        for (let x = von; x < bis; x += 1) {
          if (lauf[x] !== nr) continue;
          // Nachbarspalten berühren sich, sonst zerfiele eine steile Flanke in Striche.
          const nah = x > 0 && lauf[x - 1] === nr, weit = teil ? teil[x] * hoch : hoch;
          const o = nah ? Math.max(spitze[x], tal[x - 1]) : spitze[x], u = nah ? Math.min(tal[x], spitze[x - 1]) : tal[x];
          const y = Math.min(h - 1, Math.max(oben, Math.floor(mitte - o * weit)));
          stift.fillRect(x, y, 1, Math.max(1, Math.min(h, Math.ceil(mitte - u * weit)) - y));
        }
      }
    }
  }

  /** Alles, was steht, ist ab jetzt der vorige Durchlauf; mit `vergiss` verschwindet, was älter ist. */
  function altere(vergiss) {
    for (let x = 0; x < b; x += 1) sp.lauf[x] = sp.lauf[x] === 1 || (sp.lauf[x] && !vergiss) ? 2 : 0;
    ganz = true;
  }
  /** Auf der Eins gilt die Stufe zum lautesten Moment der zwei Takte im Bild. */
  function messe() {
    let laut = 0;
    for (let x = 0; x < b; x += 1) if (sp.lauf[x]) laut = Math.max(laut, sp.spitze[x], -sp.tal[x]);
    const neu = stufeNach(stufe, laut);
    if (neu !== stufe) { stufe = neu; ganz = true; }
  }

  /** Legt den Vorrat auf die `n` Spalten ab `letzt.x`; die ersten `luecke` davon hat niemand gemessen, dort bleibt, was steht. */
  function lege(n, luecke, z) {
    const a = letzt, m = vorrat.length / 2, neu = n - luecke;
    for (let c = 0; c < n; c += 1) {
      const x = (a.x + c) % b, k = c - luecke;
      if (x === 0) altere(true);
      if (x === 0 || x === b >> 1) messe();
      if (k < 0) continue;
      const von = Math.min(m - 1, Math.floor(k * m / neu)), bis = Math.max(von + 1, Math.floor((k + 1) * m / neu)), t = (k + 1) / neu;
      let u = 1, o = -1;
      for (let i = von; i < bis; i += 1) { u = Math.min(u, vorrat[2 * i]); o = Math.max(o, vorrat[2 * i + 1]); }
      sp.tal[x] = u; sp.spitze[x] = o; sp.hand[x] = z.hand ? 1 : 0; sp.lauf[x] = 1;
      sp.mitten[x] = a.mitten + (z.mitten - a.mitten) * t; sp.hoehen[x] = a.hoehen + (z.hoehen - a.hoehen) * t;
    }
  }

  /** Wo eine Messung auf dem Band endet (0 bis 1) und wie breit sie ist. Ab Fassung 4 trägt sie ihre Stelle im Takt selbst,
   *  davor gilt der Abspielkopf. Sie zählt im Plan, der Kopf im Muster: Um ganze Schläge dürfen beide auseinanderliegen. */
  function platzVon(messung, lage) {
    const beat = messung.tick / PPQ;
    if (!Number.isFinite(beat) || !(messung.bpm > 0) || !(messung.huelleS > 0)) return { ende: lage, breit: null };
    const stelle = (beat + Math.round(lage * SCHLAEGE - beat)) / SCHLAEGE;
    return { ende: stelle - Math.floor(stelle), breit: messung.huelleS * messung.bpm / 60 / SCHLAEGE * b };
  }
  const leere = () => { vorrat = []; vorratBreit = 0; };

  return {
    stufe: () => stufe,
    /** Malt alles neu (andere Farben). */
    male() { male(); },
    /** Größe in Bildpunkten, `zeile` davon oben für die Schlagzahlen. Zieht jemand am Dock, geht die Welle auf der neuen Breite
     *  weiter; ohne Fläche (der Reiter ist zu) schreibt sie auf der alten mit. */
    groesse(breite, hoch, zeile) {
      h = breite ? hoch : 0; oben = zeile;
      if (!h) return;
      if (b !== breite) {
        if (letzt) { letzt.x = Math.min(breite - 1, Math.floor(letzt.x * breite / b)); vorratBreit *= breite / b; }
        sp = umspannen(sp, breite); b = breite;
      }
      male();
    },
    /** Das nächste Bild setzt neu an, wo immer es liegt. */
    trenne() { letzt = null; leere(); },
    /** Nimmt eine Messung aus `abonniere`. `lage`: der Abspielkopf auf dem Band, `null` im Stand; `hand`: ob ein Griff hält. */
    nimm(messung, lage, hand) {
      // Angehalten bleibt das Bild stehen; geht es an derselben Stelle weiter, läuft die Welle weiter.
      if (lage === null) { pause = true; leere(); return; }
      const fein = messung.huelleFein, { ende, breit } = platzVon(messung, lage);
      if (!messung.da) vorrat.push(0, 0);
      else if (fein) for (const w of fein) vorrat.push(Math.max(-1, Math.min(1, w)));
      else for (const w of messung.huelle) vorrat.push(w / 127);
      vorratBreit += breit ?? 0;
      const [mitten, hoehen] = toene(messung.spektrum);
      const jetzt = { x: Math.min(b - 1, Math.floor(ende * b + 1e-6)), mitten, hoehen, hand };
      // Über den Rand geht es vorn weiter. Ein Haar zurück ist kein Sprung: Der Kopf ist gleich wieder an seiner Stelle.
      const n = letzt ? (jetzt.x - letzt.x + b) % b : 0;
      if (n > b * RUCK) { leere(); return; }
      // Ein Sprung im Lied setzt neu an, statt quer durchs Bild zu malen.
      if (!letzt || n > b / SCHLAEGE || (pause && breit === null)) { leere(); letzt = jetzt; pause = false; sprung = true; return; }
      if (!n) { if (vorrat.length > 16 * HUELLE) vorrat.splice(0, vorrat.length - 16 * HUELLE); return; }
      if (sprung) altere(false);
      // Stockte die Anzeige, fehlt dieser Zeit die Messung: Dort bleibt der vorige Durchlauf, statt dass sich der Klang darüber streckt.
      const luecke = breit === null ? 0 : Math.round(n - vorratBreit), von = letzt.x;
      lege(n, luecke > 2 && luecke < n ? luecke : 0, jetzt);
      letzt = jetzt;
      if (ganz) male(); else male(von, n + spalt());
      pause = sprung = ganz = false;
      leere();
    },
  };
}

const stufenwort = (db) => `${db < 0 ? '−' : ''}${Math.abs(db)} dB`;

/** So lange (ms) ohne ein Bild aus der Zeichenschleife gilt das Studio als verlassen. */
const RUHE_MS = 500;
const laeufe = new WeakMap();

/**
 * Schreibt mit, solange im Studio etwas klingt, auch bei geschlossenem Reiter: Wer die Griffe öffnet, sieht sofort die letzten zwei
 * Takte. Gemalt wird nur, was zu sehen ist. Ein Lauf je Studio.
 * @param {object} studio `beiBild` und `adresse`: Der globale Sequenzer steht vor dem Hörpegel auf dem Band, ein Deck-Sequenzer
 *   klingt durch seinen Kanalzug und steht darum so da, wie die Summe ihn hat
 */
export function begleite(studio) {
  const da = laeufe.get(studio);
  if (da) return da;
  const leinwand = document.createElement('canvas');
  let ab = null, rate = 0, quelle = '', ort = null, bildUm = 0;
  const lauf = { leinwand, bild: null, offen: false, stumm: false, hand: () => false, farben: null, beiKopf: null, beiMessung: null, bestelle };
  lauf.bild = erstelleBandbild(leinwand.getContext('2d'), () => lauf.farben());
  function bestelle() {
    const soll = lauf.stumm ? 0 : lauf.offen ? 60 : ort ? 30 : 0, von = (studio.adresse?.() ?? 'global') === 'global' ? 'studio' : 'summe';
    if (soll === rate && (!soll || von === quelle)) return;
    // Erst anmelden, dann abmelden: So bleibt die Verbindung, und es fehlt kein Stück Welle.
    const vorher = ab;
    rate = soll; quelle = von;
    ab = soll ? abonniere({ quelle: von }, nimm, { bilder: soll }) : null;
    vorher?.();
    if (!soll) lauf.bild.trenne();
  }
  function nimm(messung) {
    // Eine ältere Engine misst nicht: dann gibt es kein Band.
    if (messung.absage) { lauf.stumm = true; bestelle(); } else {
      if (!lauf.offen && performance.now() - bildUm > RUHE_MS) { ort = null; bestelle(); return; }
      lauf.bild.nimm(messung, ort?.lage ?? null, lauf.hand());
    }
    lauf.beiMessung?.();
  }
  studio.beiBild?.((o) => {
    bildUm = performance.now();
    // Nicht `tick`: Angehalten ist das die Stelle, an der es weiterginge.
    ort = lageNach(ort, o.klingtTick);
    bestelle();
    if (lauf.offen) lauf.beiKopf?.(ort);
  });
  laeufe.set(studio, lauf);
  return lauf;
}

/**
 * @param {HTMLElement} wirt bekommt Leinwand und Kopf; seine Größe kommt aus dem Stylesheet
 * @param {object} studio nur `beiBild`
 * @param {() => boolean} hand ob gerade ein Griff gehalten wird
 */
export function laufband(wirt, studio, hand = () => false) {
  const lauf = begleite(studio), { bild, leinwand } = lauf, kopf = document.createElement('i'), mass = document.createElement('span');
  leinwand.className = 'laufband-bild'; kopf.className = 'laufband-kopf'; kopf.hidden = true;
  mass.className = 'laufband-mass wortstapel'; mass.setAttribute('aria-hidden', 'true');
  const zahlen = document.createElement('div'); zahlen.className = 'laufband-schlaege'; zahlen.setAttribute('aria-hidden', 'true');
  for (let i = 0; i < SCHLAEGE; i += 1) zahlen.append(Object.assign(document.createElement('span'), { textContent: String(i % 4 + 1) }));
  wirt.classList.add('laufband');
  wirt.setAttribute('role', 'img');
  wirt.append(zahlen, leinwand, mass, kopf);
  let breite = 0, farben = null, gezeigt = null;

  function leseFarben() {
    const s = getComputedStyle(wirt), f = (name) => s.getPropertyValue(name).trim();
    const neu = [f('--band-tief'), f('--band-mitte'), f('--band-hoch')], glas = f('--gb-glas'), haut = f('--band-hand');
    return {
      neu, alt: neu.map((ton) => `color-mix(in srgb, ${ton} ${VORIGER}%, ${glas})`),
      hand: `color-mix(in srgb, ${haut} ${HAND}%, transparent)`, handAlt: `color-mix(in srgb, ${haut} ${HAND_VORIGER}%, transparent)`,
    };
  }
  const kopfLauf = laeufer(kopf), masswort = wortstapel(mass, stufenwort(bild.stufe()));
  function zeigeStufe() {
    if (lauf.stumm) wirt.hidden = true;
    if (bild.stufe() === gezeigt) return;
    gezeigt = bild.stufe();
    masswort.zeige(stufenwort(gezeigt));
    wirt.setAttribute('aria-label', `Die letzten zwei Takte der Summe, Maßstab ${stufenwort(gezeigt)}`);
  }
  function rueckeKopf(ort) {
    if (kopf.hidden !== !ort) kopf.hidden = !ort;
    if (ort) kopfLauf.setze(ort.lage * breite); else kopfLauf.halte();
  }
  Object.assign(lauf, { hand, farben: () => (farben ??= leseFarben()), beiKopf: rueckeKopf, beiMessung: zeigeStufe });
  zeigeStufe();

  /** Das Maß des Bandes. */
  let platz = [0, 0, 0];
  const messer = new ResizeObserver(([e]) => {
    const d = Math.min(2, globalThis.devicePixelRatio || 1), b = Math.round(e.contentRect.width * d), h = Math.round(e.contentRect.height * d);
    breite = e.contentRect.width;
    if (b && h) { leinwand.width = b; leinwand.height = h; }
    platz = [b, h, Math.min(h - 1, Math.round(ZEILE_PX * d))];
    if (lauf.offen) bild.groesse(...platz);
  });
  messer.observe(wirt);
  const themenwache = new MutationObserver(() => { farben = null; bild.male(); });
  themenwache.observe(document.documentElement, { attributes: true, attributeFilter: ['data-thema'] });

  return {
    sichtbar(ja) {
      lauf.offen = ja;
      bild.groesse(...(ja ? platz : [0, 0, 0]));
      lauf.bestelle();
      if (ja) zeigeStufe(); else rueckeKopf(null);
    },
    weg() { this.sichtbar(false); bild.groesse(0, 0, 0); messer.disconnect(); themenwache.disconnect(); },
  };
}
