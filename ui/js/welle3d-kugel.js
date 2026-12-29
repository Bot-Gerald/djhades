// Die Klangkugel der 3D-Ansicht eines Decks (Stil „Kugel“): nicht die Zeit, sondern was am Abspielkopf jetzt klingt.
//
// Eine Kugel aus leuchtenden Teilchen in der Mitte der Bühne, durch die man hindurchsieht; ihre Schale strömt mit dem
// Takt in Bändern um die Achse (im Mittel eine Umdrehung in rund 50 Schlägen), und Vorder- und Rückseite wandern
// gegeneinander.
import { perspektive, blickAuf, mat4Mal, augeAusWinkeln } from './welle3d-mathe.js';
import {
  EBENEN, BREITENGRADE, BREITEN_WERTE, STRAHLEN, RING_MS, KOMMT, neueKugel, planeKugel, schlagUndTakt,
} from './welle3d-kugel-ebenen.js';
import { erzeugeKugelZeichner, DATEN_BREITE, DATEN_HOEHE, KUGEL_ANTEIL } from './welle3d-kugel-gl.js';
import { linearAusSrgb } from './welle3d-glatt.js';

/**
 * Die drei Blicke auf die Kugel (dieselben Knöpfe wie bei den anderen Stilen): Winkel, `vorlauf` für die Sicht der
 * Zeitachse (wie dort), `fuellung` ist der Radius der Kugel in Anteilen der halben Bühnenhöhe, `versatz` rückt sie nach
 * unten (Platz für die Krone). Anflug geht näher heran und schaut von oben.
 */
export const BLICKE_KUGEL = Object.freeze({
  schraeg: Object.freeze({ azimutGrad: 20, neigungGrad: 22, vorlauf: 0.25, fuellung: 0.5, versatz: -0.08 }),
  flach: Object.freeze({ azimutGrad: 0, neigungGrad: 4, vorlauf: 0.25, fuellung: 0.5, versatz: -0.06 }),
  anflug: Object.freeze({ azimutGrad: -30, neigungGrad: 38, vorlauf: 0.08, fuellung: 0.62, versatz: -0.13 }),
});

const FOV_Y_RAD = (30 * Math.PI) / 180;
/** Atmen und Stoß (Anteile des Radius), Hub der Wellen und Zacken; bei weniger Bewegung die Hälfte. */
const ATMEN = 0.055;
const STOSS = 0.075;
const WELLE_HUB = 0.05;
const ZACKE_HUB = 0.32;
/** Die Mitten liegen zwischen 62° Süd und 62° Nord; darüber steht die Krone. */
const BREITE_RAD = Object.freeze([(-62 * Math.PI) / 180, (62 * Math.PI) / 180]);
/** Die Wellen laufen mit dem Kopf (Pause hält sie an); bei weniger Bewegung mit einem Drittel. Schleife 2π · 1000 s. */
const ZEIT_SCHLEIFE = 2 * Math.PI * 1000;
/** Die Kugel dreht sich einmal in so vielen Schlägen; ohne Raster mit so vielen Radiant je Sekunde. */
const DREH_SCHLAEGE = 32;
const DREH_OHNE_RASTER = 0.22;
/** Ein Hauch Licht in der Bildmitte hinter der Kugel (linear): Der Raum hat Tiefe, auch wenn nichts klingt. */
const TIEFE = Object.freeze([0.0012, 0.0018, 0.0035]);
/** Die Beschriftung (CSS-Pixel). */
const SCHRIFT_PX = 12;
const KOPF_PX = 10;
const ZEILE_PX = 22;
const RAND_PX = 18;
const ZEIGER_X = 82;
const ZEIGER_B = 96;
const ZEIGER_H = 5;
const NAMEN = Object.freeze(['Bass', 'Beat', 'Melodie', 'Höhen']);
const ERSATZ_BAND = Object.freeze(['#1e5eff', '#ff8a1e', '#f0f0f0']);
/** Die Farbe des Abspielkopfs, falls die Seite keine nennt (`--wf-hell`, sRGB 0 … 1). */
const ERSATZ_KOPF = Object.freeze([0.824, 0.6, 0.133]);

function klemme(x, unten, oben) { return Math.min(oben, Math.max(unten, x)); }

/** `#rrggbb` oder `#rgb` als `[r, g, b]` in 0 … 1. */
function rgb(hex) {
  let h = String(hex ?? '').replace('#', '');
  if (h.length === 3) h = h.split('').map((c) => c + c).join('');
  const n = Number.parseInt(h, 16);
  return Number.isFinite(n) ? [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255] : [0.5, 0.5, 0.5];
}

const css = (c) => `rgb(${Math.round(c[0] * 255)},${Math.round(c[1] * 255)},${Math.round(c[2] * 255)})`;
const mische = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
const linear = (c) => [linearAusSrgb(c[0]), linearAusSrgb(c[1]), linearAusSrgb(c[2])];

/**
 * Die Farben der vier Ebenen aus der Wellenpalette (`band` als Hex-Texte, tief/mitte/hoch): Bass tief, Beat mitte und
 * hoch zur Hälfte, Melodie mitte, Höhen hoch — als `[r, g, b]` (0 … 1) in der Reihenfolge von Ebenen.
 *
 * @param {string[]} band
 * @returns {number[][]}
 */
export function ebenenFarben(band) {
  const b = Array.isArray(band) && band.length >= 3 ? band : ERSATZ_BAND;
  const tief = rgb(b[0]);
  const mitte = rgb(b[1]);
  const hoch = rgb(b[2]);
  return [tief, mische(mitte, hoch, 0.5), mitte, hoch];
}

/**
 * Dieselben vier Farben für die Grafikkarte: aus der Palette als `[r, g, b]` (sRGB, 0 … 1) in lineares Licht gerechnet —
 * die Teilchen addieren Licht, und kodiert wird erst im Abbild der Leuchtbühne.
 *
 * @param {number[][]} band
 * @returns {number[][]}
 */
export function ebenenFarbenLinear(band) {
  const b = Array.isArray(band) && band.length >= 3 && band.every((c) => Array.isArray(c) && c.length >= 3)
    ? band : ERSATZ_BAND.map(rgb);
  const tief = linear(b[0]);
  const mitte = linear(b[1]);
  const hoch = linear(b[2]);
  return [tief, mische(mitte, hoch, 0.5), mitte, hoch];
}

/**
 * Die Kamera der Kugel: Sie blickt auf den Mittelpunkt, der Abstand folgt aus der gewünschten Füllung (der Radius 1
 * erscheint bei `fuellung` der halben Höhe, auf schmalen Bühnen weniger), und der Ausschnitt rückt um `versatz` nach
 * unten. `mitte` ist der Mittelpunkt in Anteilen der Breite und Höhe (von unten), `radiusAnteil(R)` der Radius einer
 * Kugel mit Radius R in Anteilen der Höhe.
 */
export function kugelKamera({ azimutGrad, neigungGrad, breitePx, hoehePx, fuellung, versatz }) {
  const aspekt = breitePx > 0 && hoehePx > 0 ? breitePx / hoehePx : 1;
  const t = Math.tan(FOV_Y_RAD / 2);
  const f = Math.min(fuellung, 0.42 * aspekt);
  const theta = Math.atan(f * t);
  const abstand = 1 / Math.sin(theta);
  const auge = augeAusWinkeln([0, 0, 0], abstand, (azimutGrad * Math.PI) / 180, (neigungGrad * Math.PI) / 180);
  const projektion = perspektive(FOV_Y_RAD, aspekt, Math.max(0.05, abstand - 2.5), abstand + 2.5);
  const ansicht = blickAuf(auge, [0, 0, 0], [0, 1, 0]);
  const rueck = new Float32Array(16);
  rueck[0] = 1;
  rueck[5] = 1;
  rueck[10] = 1;
  rueck[15] = 1;
  rueck[13] = versatz;
  const mvp = mat4Mal(rueck, mat4Mal(projektion, ansicht));
  return {
    mvp,
    auge,
    abstand,
    mitte: [0.5, (versatz + 1) / 2],
    radiusAnteil: (R) => (R / Math.sqrt(Math.max(1e-6, abstand * abstand - R * R))) / t / 2,
  };
}

/**
 * Die Achsen der Bildebene in der Welt zu einem Auge, das auf den Ursprung blickt: `rechts` und `oben`, je normiert. In
 * ihr liegen die Ringe der Vorschau, damit sie aus jedem Blick Kreise um die Kugel bleiben.
 */
export function bildAchsen(auge) {
  const l = Math.hypot(auge[0], auge[1], auge[2]) || 1;
  const z = [auge[0] / l, auge[1] / l, auge[2] / l];
  const lr = Math.hypot(z[2], z[0]);
  const rechts = lr > 1e-6 ? [z[2] / lr, 0, -z[0] / lr] : [1, 0, 0];
  const oben = [z[1] * rechts[2] - z[2] * rechts[1], z[2] * rechts[0] - z[0] * rechts[2], z[0] * rechts[1] - z[1] * rechts[0]];
  return { rechts, oben };
}

/**
 * Wo im Takt die Dateisekunde `s` liegt: `phase` 0 … 1 (0 ist die Eins) und die Schläge je Takt — oder `null` ohne
 * Raster. Danach läuft der Kopf des Taktrings.
 */
export function taktLage(s, raster) {
  if (!raster || !(raster.intervalS > 0) || !(raster.beatsPerBar >= 1) || !Number.isFinite(raster.ersterTaktS) || !Number.isFinite(s)) return null;
  const lage = (s - raster.ersterTaktS) / (raster.beatsPerBar * raster.intervalS);
  return { phase: lage - Math.floor(lage), schlaege: raster.beatsPerBar };
}

/** Takte (mit Raster) oder Sekunden bis zu einem Einsatz, als kurzer Text: „in 1,5 Takten“ oder „in 2,8 s“. */
export function inText(inS, raster) {
  const zahl = (x) => x.toFixed(1).replace('.', ',');
  if (raster && raster.intervalS > 0 && raster.beatsPerBar >= 1) {
    const takte = zahl(inS / schlagUndTakt(raster).taktS);
    return takte === '1,0' ? 'in 1 Takt' : `in ${takte} Takten`;
  }
  return `in ${zahl(inS)} s`;
}

/**
 * Die Kugel einer Seite: Zustand der Ebenen, Zeichner (erst, wenn der Zeichner der Seite steht), Kamera und
 * Beschriftung. Nichts davon ist global; die Seite hält das Objekt.
 */
export function erzeugeKugel() {
  const z = neueKugel();
  let zeichner = null;
  let zeichnerFehler = '';
  let kam = null;
  let kamSchluessel = '';
  let achsen = null;
  const daten = new Float32Array(DATEN_BREITE * DATEN_HOEHE * 4);
  const bild = {
    pufferPx: [1, 1], pxSkala: 1, mvp: null, auge: [0, 0, 1], rechts: [1, 0, 0], oben: [0, 1, 0], abstand: 4, weltAnteil: 0.25,
    radius: 1, zeit: 0, drehung: 0, welleHub: WELLE_HUB, zackeHub: ZACKE_HUB, saat: [0, 0], breite: BREITE_RAD, daten,
    pegel: new Float32Array(4), kick: 0, datenAnteil: 0, ruhig: false, ringe: new Float32Array(6),
    kommt: new Float32Array(8), kommtFarben: new Float32Array(6), takt: [-1, 4], anteil: 1, hell: false,
    farben: { grund: null, grundSrgb: null, tiefe: TIEFE, bass: null, beat: null, melodie: null, hoch: null, kopf: null },
  };
  let glQuelle = null;
  let farbenGlEbenen = null;
  let grundLinear = null;
  let kopfLinear = null;
  const farbenGlFuer = (farbenGl) => {
    if (farbenGl !== glQuelle || !farbenGlEbenen) {
      farbenGlEbenen = ebenenFarbenLinear(farbenGl?.band);
      grundLinear = linear(farbenGl?.grund ?? [0, 0, 0]);
      // Der Kopf des Taktrings trägt die Farbe des Abspielkopfs (Bernstein heißt „läuft“).
      kopfLinear = linear(farbenGl?.kopf ?? ERSATZ_KOPF);
      glQuelle = farbenGl;
    }
    return farbenGlEbenen;
  };
  let farbQuelle = null;
  let farbenEbenen = null;
  const farbenFuer = (band) => {
    if (band !== farbQuelle || !farbenEbenen) { farbenEbenen = ebenenFarben(band); farbQuelle = band; }
    return farbenEbenen;
  };

  function kamera(winkel, blick, breite, hoehe) {
    const b = BLICKE_KUGEL[blick] ?? BLICKE_KUGEL.schraeg;
    const schluessel = `${winkel.azimutGrad},${winkel.neigungGrad},${blick},${breite},${hoehe}`;
    if (schluessel !== kamSchluessel || !kam) {
      kam = kugelKamera({
        azimutGrad: winkel.azimutGrad, neigungGrad: winkel.neigungGrad, breitePx: breite, hoehePx: hoehe,
        fuellung: b.fuellung, versatz: b.versatz,
      });
      achsen = bildAchsen(kam.auge);
      kamSchluessel = schluessel;
    }
    return kam;
  }

  function radiusJetzt(ruhig) {
    const k = ruhig ? 0.5 : 1;
    return 1 + k * (ATMEN * z.pegel[0] + STOSS * z.kick);
  }

  function holeZeichner(canvas) {
    if (zeichner || zeichnerFehler || !canvas) return zeichner;
    const e = erzeugeKugelZeichner(canvas);
    if (e.ok) zeichner = e.zeichner;
    else zeichnerFehler = e.text;
    return zeichner;
  }

  return {
    /** Ein Bild planen (welle3d-kugel-ebenen.js, planeKugel): `true`, wenn neu gezeichnet werden muss. */
    plane(e) { return planeKugel(z, e); },

    /** Ruht die Kugel (Deck steht, alles abgeklungen)? Dann braucht sie kein Bild. */
    ruht() { return z.ruht; },

    /** Programme der Kugel im Hintergrund bauen, sobald der Zeichner der Seite steht. */
    vorbereiten(canvas) { return holeZeichner(canvas)?.vorbereiten() ?? 'fehler'; },

    /**
     * Zeichnet die Kugel in den Puffer der Seite. `pb` ist der Ausschnitt der Qualitätsstufe (Gerätepixel und `dpr`),
     * `buehne` die Bühne in CSS-Pixeln, `farbenGl` die Displayfarben der Seite (`grund`, `band` als `[r, g, b]`, `hell`
     * für das helle Erscheinungsbild), `qStufe` die Qualitätsstufe.
     */
    zeichne(canvas, { pb, winkel, blick, buehne, farbenGl, kopfS, jetztMs, ruhig, raster, qStufe = 0 }) {
      const zr = holeZeichner(canvas);
      if (!zr) return false;
      const k = kamera(winkel, blick, buehne.b, buehne.h);
      const radius = radiusJetzt(ruhig);
      const farben = farbenGlFuer(farbenGl);
      bild.pufferPx[0] = pb.b;
      bild.pufferPx[1] = pb.h;
      bild.pxSkala = pb.dpr;
      bild.mvp = k.mvp;
      bild.auge = k.auge;
      bild.rechts = achsen.rechts;
      bild.oben = achsen.oben;
      bild.abstand = k.abstand;
      bild.weltAnteil = k.radiusAnteil(1);
      bild.radius = radius;
      const uhr = Number.isFinite(kopfS) ? kopfS : 0;
      const gebremst = ruhig ? uhr / 3 : uhr;
      bild.zeit = (gebremst % ZEIT_SCHLEIFE + ZEIT_SCHLEIFE) % ZEIT_SCHLEIFE;
      // Die Drehung hängt am Kopf: eine Umdrehung in 32 Schlägen. Sie steht, wenn das Deck steht, und springt mit ihm.
      const schlagS = raster && raster.intervalS > 0 ? raster.intervalS : 0;
      const dreh = schlagS > 0 ? (2 * Math.PI * gebremst) / (schlagS * DREH_SCHLAEGE) : DREH_OHNE_RASTER * gebremst;
      bild.drehung = dreh % (2 * Math.PI * 100);
      // Der Taktring: wo im Takt der Kopf steht (0 … 1) und wie viele Schläge der Takt hat; ohne Raster gibt es ihn nicht.
      const lage = taktLage(uhr, raster);
      bild.takt[0] = lage ? lage.phase : -1;
      bild.takt[1] = lage ? lage.schlaege : 4;
      bild.welleHub = ruhig ? WELLE_HUB / 2 : WELLE_HUB;
      bild.zackeHub = ruhig ? ZACKE_HUB / 2 : ZACKE_HUB;
      bild.saat[0] = z.saat;
      bild.saat[1] = z.saatAlt;
      bild.farben.grund = grundLinear;
      bild.farben.grundSrgb = farbenGl?.grund ?? null;
      bild.farben.bass = farben[0];
      bild.farben.beat = farben[1];
      bild.farben.melodie = farben[2];
      bild.farben.hoch = farben[3];
      bild.farben.kopf = kopfLinear;
      bild.hell = Boolean(farbenGl?.hell);
      for (let e = 0; e < 4; e++) bild.pegel[e] = klemme(z.pegel[e], 0, 1);
      bild.kick = ruhig ? z.kick / 2 : z.kick;
      bild.datenAnteil = z.daten;
      bild.ruhig = Boolean(ruhig);
      bild.anteil = KUGEL_ANTEIL[klemme(Math.floor(qStufe) || 0, 0, KUGEL_ANTEIL.length - 1)];
      // Breitengrade und Strahlen in die Datentextur (Zeile 0 und 1).
      daten.fill(0);
      daten.set(z.breiten.subarray(0, BREITENGRADE * BREITEN_WERTE), 0);
      for (let j = 0; j < STRAHLEN; j++) daten[DATEN_BREITE * 4 + 4 * j] = z.strahlen[j];
      for (let i = 0; i < 3; i++) {
        const an = i < z.ringe && !ruhig;
        bild.ringe[2 * i] = an ? klemme((jetztMs - z.ringMs[i]) / RING_MS, 0, 1) : 2;
        bild.ringe[2 * i + 1] = an ? z.ringStaerke[i] : 0;
      }
      const { taktS } = schlagUndTakt(raster);
      for (let i = 0; i < 2; i++) {
        const an = i < z.kommtAnzahl;
        const nah = an ? klemme(z.kommt[i].inS / (KOMMT.takte * taktS), 0, 1) : 1;
        bild.kommt[4 * i] = an ? 1.14 + 0.9 * nah : 0;
        bild.kommt[4 * i + 1] = an ? (0.22 + 0.45 * z.kommt[i].staerke) * (1 - 0.45 * nah) : 0;
        bild.kommt[4 * i + 2] = 0;
        const fk = farben[an ? z.kommt[i].ebene : 0];
        bild.kommtFarben.set(fk, 3 * i);
      }
      return zr.zeichne(bild);
    },

    /**
     * Die Beschriftung über der Kugel (Canvas 2D, in CSS-Pixeln mal `dpr`): links die vier Ebenen mit Namen,
     * Pegelzeiger und Anteil (oder dem nächsten Einsatz), beim Bass ein Punkt, der mit dem Kick aufleuchtet; neben den
     * Ringen der Vorschau ihr Satz; „lädt …“, solange am Kopf kein Spektrum liegt. `mitTrack` falsch: nur leeren.
     */
    schrift(ctx, { dpr, buehne, farben, familie, mitTrack, winkel, blick, raster }) {
      if (!ctx) return;
      const leinwand = ctx.canvas;
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.globalAlpha = 1;
      ctx.globalCompositeOperation = 'source-over';
      if (leinwand) ctx.clearRect(0, 0, leinwand.width, leinwand.height);
      if (!mitTrack || !(buehne.b > 0 && buehne.h > 0)) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      const k = kamera(winkel, blick, buehne.b, buehne.h);
      const mx = k.mitte[0] * buehne.b;
      const my = (1 - k.mitte[1]) * buehne.h;
      const rpx = k.radiusAnteil(bild.radius) * buehne.h;
      const fa = farbenFuer(farben.band);
      const halo = farben.display || '#010409';
      ctx.textBaseline = 'middle';
      ctx.lineJoin = 'round';
      ctx.lineWidth = 3;
      ctx.strokeStyle = halo;
      const daten = z.daten > 0.5;
      const oben = Math.round(klemme(my - (ZEILE_PX * EBENEN.length) / 2, 8 + ZEILE_PX * 0.7, buehne.h - ZEILE_PX * EBENEN.length - 8));
      // Über den Spalten steht, was sie messen: Der Zeiger ist der Pegel der Ebene in ihrem eigenen Fenster, die Zahl
      // ihr Anteil am Klang — zwei Maße, die ohne ihre Namen wie ein Widerspruch aussähen.
      ctx.font = `${KOPF_PX}px ${familie}`;
      ctx.textAlign = 'left';
      ctx.fillStyle = farben.gedaempft || '#8b949e';
      const kopfY = oben - ZEILE_PX * 0.35;
      ctx.strokeText('Pegel', RAND_PX + ZEIGER_X, kopfY);
      ctx.fillText('Pegel', RAND_PX + ZEIGER_X, kopfY);
      ctx.strokeText('Anteil', RAND_PX + ZEIGER_X + ZEIGER_B + 10, kopfY);
      ctx.fillText('Anteil', RAND_PX + ZEIGER_X + ZEIGER_B + 10, kopfY);
      ctx.font = `${SCHRIFT_PX}px ${familie}`;
      for (let e = 0; e < EBENEN.length; e++) {
        const y = oben + e * ZEILE_PX + ZEILE_PX / 2;
        const farbe = css(fa[e]);
        const pegel = daten ? klemme(z.pegel[e], 0, 1) : 0;
        // Name und Farbpunkt.
        ctx.globalAlpha = 0.45 + 0.55 * pegel;
        ctx.fillStyle = farbe;
        ctx.beginPath();
        ctx.arc(RAND_PX + 4, y, 4, 0, 2 * Math.PI);
        ctx.fill();
        ctx.globalAlpha = 1;
        ctx.textAlign = 'left';
        ctx.fillStyle = farben.schrift || '#c9d1d9';
        ctx.strokeText(NAMEN[e], RAND_PX + 14, y);
        ctx.fillText(NAMEN[e], RAND_PX + 14, y);
        // Der Kick: ein Punkt hinter dem Namen des Basses, der mit jedem Stoß aufleuchtet.
        if (e === 0) {
          ctx.globalAlpha = 0.15 + 0.85 * klemme(z.kick, 0, 1);
          ctx.fillStyle = farbe;
          ctx.beginPath();
          ctx.arc(RAND_PX + 58, y, 3, 0, 2 * Math.PI);
          ctx.fill();
          ctx.globalAlpha = 1;
        }
        // Der Pegelzeiger: die Schiene, darauf die Stärke der Ebene.
        const x = RAND_PX + ZEIGER_X;
        ctx.fillStyle = farben.rand || '#30363d';
        ctx.fillRect(x, y - ZEIGER_H / 2, ZEIGER_B, ZEIGER_H);
        if (pegel > 0.004) {
          ctx.fillStyle = farbe;
          ctx.fillRect(x, y - ZEIGER_H / 2, Math.max(1, ZEIGER_B * pegel), ZEIGER_H);
        }
        // Rechts daneben: der nächste Einsatz dieser Ebene, sonst ihr Anteil am Klang.
        let kommt = null;
        for (let i = 0; i < z.kommtAnzahl; i++) if (z.kommt[i].ebene === e) kommt = z.kommt[i];
        ctx.textAlign = 'left';
        if (kommt) {
          ctx.fillStyle = farbe;
          ctx.globalAlpha = 0.85;
          const satz = `▸ ${inText(kommt.inS, raster)}`;
          ctx.strokeText(satz, x + ZEIGER_B + 10, y);
          ctx.fillText(satz, x + ZEIGER_B + 10, y);
          ctx.globalAlpha = 1;
        } else if (daten) {
          // Stille hat keine Zusammensetzung: unter der Schwelle der Ebenen-Rechnung ein Strich statt Rauschanteilen.
          ctx.fillStyle = farben.gedaempft || '#8b949e';
          ctx.fillText(z.anteilGilt ? `${Math.round(100 * klemme(z.anteil[e], 0, 1))} %` : '—', x + ZEIGER_B + 10, y);
        }
      }
      // Die Sätze an den Ringen der Vorschau: rechts oben am Ring, in der Farbe der Ebene.
      const { taktS } = schlagUndTakt(raster);
      for (let i = 0; i < z.kommtAnzahl; i++) {
        const v = z.kommt[i];
        const nah = klemme(v.inS / (KOMMT.takte * taktS), 0, 1);
        const r = rpx * (1.14 + 0.9 * nah);
        const w = ((52 + 14 * i) * Math.PI) / 180;
        const tx = mx + Math.sin(w) * r + 6;
        const ty = my - Math.cos(w) * r;
        ctx.textAlign = 'left';
        ctx.fillStyle = css(fa[v.ebene]);
        ctx.globalAlpha = 0.55 + 0.4 * v.staerke;
        const satz = `${NAMEN[v.ebene]} ${inText(v.inS, raster)}`;
        ctx.strokeText(satz, tx, ty);
        ctx.fillText(satz, tx, ty);
        ctx.globalAlpha = 1;
      }
      // Nur, wenn ein Spektrum kommen kann: Ohne Speicher (zu lang, keine Datei) sagt es die Meldung der Seite.
      if (!z.da && z.plan) {
        ctx.font = `13px ${familie}`;
        ctx.textAlign = 'center';
        ctx.lineWidth = 4;
        ctx.fillStyle = farben.schrift || '#c9d1d9';
        ctx.strokeText('lädt …', mx, my);
        ctx.fillText('lädt …', mx, my);
      }
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.globalAlpha = 1;
    },

    /** Zustand der Programme: 'ungebaut', 'baut', 'bereit' oder 'fehler' (mit Satz). */
    info() {
      if (zeichnerFehler) return { zustand: 'fehler', fehler: zeichnerFehler, proben: 0 };
      return zeichner ? zeichner.info() : { zustand: 'ungebaut', fehler: '', proben: 0 };
    },

    /** Alles freigeben (die Seite hat die Grafik aufgegeben). */
    verwerfen() {
      zeichner?.verwerfen();
      zeichner = null;
    },

    /** Für `data-kugel`: Programme, Daten am Kopf, Pegel, Anteile, Kick, Ringe, Vorschau. */
    diagnose() {
      const f = (x) => x.toFixed(2);
      const kommt = [];
      for (let i = 0; i < z.kommtAnzahl; i++) kommt.push(`${EBENEN[z.kommt[i].ebene]}:${f(z.kommt[i].inS)}:${f(z.kommt[i].staerke)}`);
      // Die Krone in acht Gruppen zu vier Strahlen (oben zuerst), die Melodie in acht Gruppen zu acht Breitengraden.
      const gruppen = (feld, n, schritt, versatz) => Array.from({ length: 8 }, (_, g) => {
        let s = 0;
        for (let i = 0; i < n; i++) s += feld[(g * n + i) * schritt + versatz];
        return (s / n).toFixed(1);
      }).join(',');
      return [
        this.info().zustand, `da=${z.da ? 1 : 0}`, `daten=${f(z.daten)}`, `pegel=${Array.from(z.pegel, f).join(',')}`,
        `anteil=${Array.from(z.anteil, f).join(',')}`, `kick=${f(z.kick)}`, `ringe=${z.ringe}`, `kommt=${kommt.join(';')}`,
        `ruht=${z.ruht ? 1 : 0}`, `krone=${gruppen(z.strahlen, 4, 1, 0)}`, `melodie=${gruppen(z.breiten, 8, BREITEN_WERTE, 0)}`,
      ].join('|');
    },
  };
}
