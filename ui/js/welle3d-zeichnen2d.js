/**
 * Overlay und Zeitachse der 3D-Ansicht in Canvas2D.
 *
 * Drei reine Zeichenwege: die Beschriftung über der Bühne (`zeichneOverlay`), das vorgerenderte Bild der ganzen
 * Trackübersicht (`rendereUebersicht`, einmal je Track, Größe oder Palette) und die Zeitachse darunter
 * (`zeichneZeitachse`). Alle Lagen kommen fertig aus den reinen Plänen des Einstiegs in CSS-Pixeln; dieses Modul
 * rechnet nur noch in Gerätepixel um.
 */

/** Schriftgröße der Beschriftung über der Bühne, Halo in der Displayfarbe. */
const SCHRIFT_PX = 11;
const HALO_PX = 3;
const MELDUNG_PX = 13;
/**
 * Wörter (die Bandnamen) stehen in der Schrift der Oberfläche, nicht in der Ziffernschrift, etwas größer und halbfett;
 * dieselbe Familie wie `body` in index.css. Die Bandfarbe wird für Schrift um ein Fünftel aufgehellt, damit auch das
 * dunkle Blau des Basses auf dem Display lesbar bleibt.
 */
const WORT_FAMILIE = '"Segoe UI", system-ui, sans-serif';
const WORT_PX = 12;
const BANDSCHRIFT_HELL = 0.2;
/** Die Taktuhr des Stils „Puls“: Strichbreiten je Art (CSS-Pixel), die Stelle darunter und der Satz zum Bass. */
const UHR_BREITE = Object.freeze({ kommt: 2, gespielt: 4, jetzt: 6, jetztRest: 6 });
const UHR_TEXT_PX = 15;
const UHR_ABSTAND = 10;
/** Fähnchen über der Bühne: Pfosten über dem Fuß, Fahnenhöhe, Innenrand, höchstens drei Reihen übereinander. */
const PFOSTEN_PX = 12;
const FAHNE_H = 15;
const FAHNE_RAND = 4;
const FAHNEN_REIHEN = 3;
const DREIECK_B = 9;
const DREIECK_H = 7;
/** Die Zeitachse: 96 px = Lineal 18 + Übersicht 52 + Marken 16 + Ladestreifen 4 + Rand 6. */
const ACHSE_HOEHE = 96;
const LINEAL_H = 18;
const MARKEN_H = 16;
const LADEN_H = 4;
const LUECKE = 1;
const UNTEN = 3;
const ACHSE_SCHRIFT_PX = 10;

const ERSATZ = Object.freeze({
  grund: '#010409',
  rand: '#30363d',
  kante: '#6e7681',
  schrift: '#c9d1d9',
  gedaempft: '#8b949e',
  kopf: '#d29922',
  ziel: '#5ba4cf',
  schlecht: '#f85149',
});
const SCHRIFT_ERSATZ = 'ui-monospace, "Cascadia Mono", Consolas, monospace';
/** Die Übersicht ohne Bandfarben: die Signalfarbe der Welle. */
const EINFARBIG = '#d29922';
const AUSRICHTUNG = Object.freeze({ links: 'left', mitte: 'center', rechts: 'right' });

// ── Helfer ────────────────────────────────────────────────────────────────────────────────────────────────────────

function zahl(wert, ersatz) {
  return typeof wert === 'number' && Number.isFinite(wert) ? wert : ersatz;
}

function klemme(x, a, b) {
  return x < a ? a : x > b ? b : x;
}

/** Eine Farbe als CSS-Text; `[r, g, b]` in 0…1 oder 0…255 wird zu `rgb(…)`, Leeres zum Ersatz. */
function cssFarbe(wert, ersatz) {
  if (typeof wert === 'string') return wert.trim() || ersatz;
  if (wert && typeof wert === 'object' && wert.length >= 3) {
    let r = Number(wert[0]);
    let g = Number(wert[1]);
    let b = Number(wert[2]);
    if (!(Number.isFinite(r) && Number.isFinite(g) && Number.isFinite(b))) return ersatz;
    if (r <= 1 && g <= 1 && b <= 1) {
      r *= 255;
      g *= 255;
      b *= 255;
    }
    return 'rgb(' + Math.round(klemme(r, 0, 255)) + ',' + Math.round(klemme(g, 0, 255)) + ',' + Math.round(klemme(b, 0, 255)) + ')';
  }
  return ersatz;
}

/** Die Farben, die dieses Modul braucht, als CSS-Text. `display` ist der Halo; ohne ihn gilt der Displaygrund. */
function palette(farben) {
  const f = farben ?? {};
  const grund = cssFarbe(f.grund ?? f.display, ERSATZ.grund);
  const band = Array.isArray(f.band) ? f.band.slice(0, 3).map((b) => cssFarbe(b, ERSATZ.schrift)) : [];
  return {
    grund,
    halo: cssFarbe(f.display, grund),
    rand: cssFarbe(f.rand, ERSATZ.rand),
    kante: cssFarbe(f.kante, ERSATZ.kante),
    schrift: cssFarbe(f.schrift, ERSATZ.schrift),
    gedaempft: cssFarbe(f.gedaempft, ERSATZ.gedaempft),
    kopf: cssFarbe(f.kopf, ERSATZ.kopf),
    ziel: cssFarbe(f.ziel, ERSATZ.ziel),
    schlecht: cssFarbe(f.schlecht, ERSATZ.schlecht),
    band,
    bandSchrift: band.map((b) => aufhellen(b, BANDSCHRIFT_HELL)),
  };
}

/** Eine CSS-Farbe um `anteil` zu Weiß gemischt (für Schrift in einer Bandfarbe); was nicht lesbar ist, bleibt. */
function aufhellen(css, anteil) {
  const k = kanaele(css);
  if (!k) return css;
  const m = k.map((v) => Math.round(v + (255 - v) * anteil));
  return 'rgb(' + m[0] + ',' + m[1] + ',' + m[2] + ')';
}

/** Die Schriftfamilie aus `--zahl`; kommt eine ganze Schriftangabe („11px …“), zählt nur die Familie. */
function familieAus(schrift) {
  const s = typeof schrift === 'string' ? schrift.trim() : '';
  if (!s) return SCHRIFT_ERSATZ;
  const m = /(?:^|\s)\d+(?:\.\d+)?px(?:\/\S+)?\s+(\S.*)$/.exec(s);
  return m ? m[1] : s;
}

/** Drei Kanäle 0…255 aus `#rgb`, `#rrggbb` oder `rgb(…)`, sonst `null`. */
function kanaele(css) {
  const t = String(css ?? '').trim();
  let m = /^#([0-9a-f]{3})$/i.exec(t);
  if (m) return [...m[1]].map((c) => parseInt(c + c, 16));
  m = /^#([0-9a-f]{6})/i.exec(t);
  if (m) {
    const v = parseInt(m[1], 16);
    return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
  }
  m = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)/i.exec(t);
  return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : null;
}

/** Schrift auf einer Farbfläche: dunkel oder weiß, was nach WCAG mehr Kontrast gibt (wie die Hotcue-Schrift). */
function kontrastSchrift(flaeche) {
  const k = kanaele(flaeche);
  if (!k) return '#ffffff';
  const lin = k.map((v) => {
    const c = v / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const l = 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
  const dunkel = 0.0021;   // Leuchtdichte von #05070a
  return (l + 0.05) / (dunkel + 0.05) >= 1.05 / (l + 0.05) ? '#05070a' : '#ffffff';
}

/** Die Deckkraft eines Etiketts aus seiner Stärke: schwache bleiben lesbar. */
function deckkraft(staerke) {
  return typeof staerke === 'number' && Number.isFinite(staerke) ? klemme(staerke, 0.35, 1) : 1;
}

function textVon(wert) {
  return wert === null || wert === undefined ? '' : String(wert);
}

// ── Die Zeilen der Zeitachse ──────────────────────────────────────────────────────────────────────────────────────

/**
 * Wo die Zeilen der Zeitachse liegen, in CSS-Pixeln von oben: Lineal, Übersicht, Marken, Ladestreifen. Die Übersicht
 * nimmt, was die festen Zeilen übrig lassen (52 px bei 96). Für `rendereUebersicht` gilt `uebersicht.h` als Höhe.
 *
 * @param {number} [hoehePx]
 * @returns {{lineal: {y: number, h: number}, uebersicht: {y: number, h: number}, marken: {y: number, h: number},
 *   laden: {y: number, h: number}}}
 */
export function achsenZeilen(hoehePx = ACHSE_HOEHE) {
  const h = zahl(hoehePx, ACHSE_HOEHE);
  const uebersichtH = Math.max(8, h - (LINEAL_H + MARKEN_H + LADEN_H + 3 * LUECKE + UNTEN));
  const lineal = { y: 0, h: LINEAL_H };
  const uebersicht = { y: LINEAL_H + LUECKE, h: uebersichtH };
  const marken = { y: uebersicht.y + uebersichtH + LUECKE, h: MARKEN_H };
  const laden = { y: marken.y + MARKEN_H + LUECKE, h: LADEN_H };
  return { lineal, uebersicht, marken, laden };
}

// ── Overlay über der Bühne ────────────────────────────────────────────────────────────────────────────────────────

/**
 * Die Beschriftung: Ziffern in der Ziffernschrift (Phrasenanfänge mit `fett` halbfett), die Bandnamen (`art` 'band', mit
 * `band` 0 … 2) in der Schrift der Oberfläche und in ihrer aufgehellten Bandfarbe, Pegel (`art` 'db') gedämpft. Ein
 * Bandname mit `punkt` steht auf farbigem Grund (die Legende des Pulses liegt auf der Fläche): dann in der Schriftfarbe
 * mit breitem Halo und einem Punkt in der Bandfarbe davor — Blau auf Blau wäre nicht zu lesen.
 */
function zeichneEtiketten(ctx, etiketten, f, familie) {
  if (!Array.isArray(etiketten) || etiketten.length === 0) return;
  const ziffern = SCHRIFT_PX + 'px ' + familie;
  const ziffernFett = '600 ' + SCHRIFT_PX + 'px ' + familie;
  const worte = '600 ' + WORT_PX + 'px ' + WORT_FAMILIE;
  ctx.textBaseline = 'middle';
  ctx.strokeStyle = f.halo;
  for (const e of etiketten) {
    if (!e || !Number.isFinite(e.x) || !Number.isFinite(e.y)) continue;
    const text = textVon(e.text);
    if (!text) continue;
    const wort = e.art === 'band';
    const punkt = wort && e.punkt === true;
    ctx.font = wort ? worte : e.fett ? ziffernFett : ziffern;
    ctx.lineWidth = punkt ? HALO_PX + 2 : HALO_PX;
    ctx.globalAlpha = deckkraft(e.staerke);
    ctx.textAlign = Object.hasOwn(AUSRICHTUNG, e.ausrichtung) ? AUSRICHTUNG[e.ausrichtung] : 'left';
    ctx.fillStyle = punkt ? f.schrift : wort ? (f.bandSchrift[e.band] ?? f.schrift)
      : e.art === 'db' || e.art === 'titel' ? f.gedaempft : f.schrift;
    ctx.strokeText(text, e.x, e.y);
    ctx.fillText(text, e.x, e.y);
    if (punkt) {
      const b = ctx.measureText(text).width;
      const links = ctx.textAlign === 'left' ? e.x : ctx.textAlign === 'right' ? e.x - b : e.x - b / 2;
      ctx.beginPath();
      ctx.arc(links - 8, e.y, 4.5, 0, 2 * Math.PI);
      ctx.lineWidth = 2;
      ctx.stroke();
      ctx.fillStyle = f.band[e.band] ?? f.schrift;
      ctx.fill();
    }
  }
  ctx.globalAlpha = 1;
}

/**
 * Fähnchen an der Vorderkante: `(x, y)` ist der Fuß des Pfostens. Das Fähnchen steht rechts vom Pfosten; was ein
 * linkes Fähnchen überdecken würde, rückt eine Reihe höher (höchstens drei). „C“ (der Cue) ist ein Dreieck.
 */
function zeichneFahnen(ctx, fahnen, f, familie) {
  if (!Array.isArray(fahnen) || fahnen.length === 0) return;
  const liste = fahnen.filter((fa) => fa && Number.isFinite(fa.x) && Number.isFinite(fa.y)).sort((a, b) => a.x - b.x);
  ctx.font = SCHRIFT_PX + 'px ' + familie;
  ctx.textBaseline = 'middle';
  ctx.textAlign = 'left';
  ctx.lineWidth = HALO_PX;
  ctx.strokeStyle = f.halo;
  ctx.globalAlpha = 1;
  const reihenEnde = new Array(FAHNEN_REIHEN).fill(-Infinity);
  for (const fa of liste) {
    const text = textVon(fa.text);
    const farbe = cssFarbe(fa.farbe, f.schrift);
    const dreieck = fa.form === 'dreieck' || (fa.form === undefined && text === 'C');
    const textBreite = text ? ctx.measureText(text).width : 0;
    const breite = dreieck ? DREIECK_B / 2 + (text ? 3 + textBreite : 0) : Math.max(FAHNE_H, textBreite + 2 * FAHNE_RAND);
    let reihe = 0;
    while (reihe < FAHNEN_REIHEN - 1 && fa.x < reihenEnde[reihe] + 2) reihe += 1;
    reihenEnde[reihe] = Math.max(reihenEnde[reihe], fa.x + breite);
    const fuss = fa.y;
    const oben = fuss - PFOSTEN_PX - reihe * (FAHNE_H + 2);
    ctx.fillStyle = farbe;
    ctx.fillRect(fa.x - 0.5, oben, 1, fuss - oben);
    if (dreieck) {
      ctx.beginPath();
      ctx.moveTo(fa.x - DREIECK_B / 2, oben - DREIECK_H);
      ctx.lineTo(fa.x + DREIECK_B / 2, oben - DREIECK_H);
      ctx.lineTo(fa.x, oben);
      ctx.closePath();
      ctx.fill();
      if (text) {
        const tx = fa.x + DREIECK_B / 2 + 3;
        const ty = oben - DREIECK_H / 2;
        ctx.strokeText(text, tx, ty);
        ctx.fillText(text, tx, ty);
      }
    } else {
      ctx.fillRect(fa.x - 0.5, oben - FAHNE_H, breite, FAHNE_H);
      if (text) {
        ctx.fillStyle = cssFarbe(fa.schriftfarbe, kontrastSchrift(farbe));
        ctx.fillText(text, fa.x - 0.5 + FAHNE_RAND, oben - FAHNE_H / 2 + 0.5);
      }
    }
  }
}

/** „◂ Kopf T 85“ am linken oder rechten Rand, wenn der Kopf außerhalb der Sicht steht. Die Spitze zeichnet das Modul. */
function zeichnePfeil(ctx, pfeil, f, familie, breite, hoehe) {
  if (!pfeil || !(breite > 0 && hoehe > 0)) return;
  const rechts = pfeil.seite === 'rechts';
  const text = textVon(pfeil.text).replace(/^[\s◂◀←<]+/, '').replace(/[\s▸▶→>]+$/, '');
  ctx.font = SCHRIFT_PX + 'px ' + familie;
  ctx.textBaseline = 'middle';
  ctx.textAlign = 'left';
  const tb = text ? ctx.measureText(text).width : 0;
  const spitze = 7;
  const h = 18;
  const w = 4 + spitze + 4 + tb + 6;
  const y = Number.isFinite(pfeil.y) ? pfeil.y : Math.round(hoehe * 0.42);
  const x0 = Number.isFinite(pfeil.x) ? pfeil.x : rechts ? breite - 8 - w : 8;
  ctx.globalAlpha = 0.85;
  ctx.fillStyle = f.halo;
  ctx.fillRect(x0, y - h / 2, w, h);
  ctx.globalAlpha = 0.6;
  ctx.strokeStyle = f.kopf;
  ctx.lineWidth = 1;
  ctx.strokeRect(x0 + 0.5, y - h / 2 + 0.5, w - 1, h - 1);
  ctx.globalAlpha = 1;
  ctx.fillStyle = f.kopf;
  ctx.beginPath();
  if (rechts) {
    const basis = x0 + w - 4 - spitze;
    ctx.moveTo(basis, y - 5);
    ctx.lineTo(basis + spitze, y);
    ctx.lineTo(basis, y + 5);
  } else {
    const basis = x0 + 4 + spitze;
    ctx.moveTo(basis, y - 5);
    ctx.lineTo(basis - spitze, y);
    ctx.lineTo(basis, y + 5);
  }
  ctx.closePath();
  ctx.fill();
  if (text) {
    ctx.fillStyle = f.schrift;
    ctx.fillText(text, rechts ? x0 + 6 : x0 + 4 + spitze + 4, y + 0.5);
  }
}

/**
 * Die Taktuhr des Stils „Puls“ (`pulsBeschriftung` in welle3d-schwingen.js): Bögen je Takt der Phrase — kommende dünn und
 * hell, gespielte halb in der Kopffarbe, der laufende kräftig bis zur Stelle —, jeder mit dunklem Saum, damit er auf
 * der bunten Fläche steht; Kerben an jedem vierten Takt; über der Fläche die Stelle („T 53.2“) und, wenn es einen gibt,
 * der Satz zum Bass in der Bassfarbe.
 */
function zeichneUhr(ctx, uhr, f, familie) {
  if (!uhr || !Array.isArray(uhr.segmente)) return;
  ctx.lineCap = 'round';
  const pfad = (art) => {
    ctx.beginPath();
    for (const s of uhr.segmente) {
      if (s.art !== art || !Array.isArray(s.punkte) || s.punkte.length < 2) continue;
      ctx.moveTo(s.punkte[0][0], s.punkte[0][1]);
      for (let i = 1; i < s.punkte.length; i++) ctx.lineTo(s.punkte[i][0], s.punkte[i][1]);
    }
  };
  for (const art of ['kommt', 'gespielt', 'jetztRest', 'jetzt']) {
    pfad(art);
    ctx.lineWidth = UHR_BREITE[art] + 3;
    ctx.strokeStyle = f.halo;
    ctx.globalAlpha = 0.55;
    ctx.stroke();
    ctx.lineWidth = UHR_BREITE[art];
    ctx.strokeStyle = art === 'kommt' ? f.schrift : f.kopf;
    ctx.globalAlpha = art === 'kommt' ? 0.5 : art === 'gespielt' ? 0.55 : art === 'jetztRest' ? 0.3 : 1;
    ctx.stroke();
  }
  ctx.lineWidth = 2;
  ctx.strokeStyle = f.schrift;
  ctx.globalAlpha = 0.6;
  ctx.beginPath();
  for (const k of Array.isArray(uhr.kerben) ? uhr.kerben : []) {
    ctx.moveTo(k[0][0], k[0][1]);
    ctx.lineTo(k[1][0], k[1][1]);
  }
  ctx.stroke();
  ctx.lineCap = 'butt';
  ctx.globalAlpha = 1;
  if (!Number.isFinite(uhr.x) || !Number.isFinite(uhr.y)) return;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.lineWidth = HALO_PX + 1;
  ctx.strokeStyle = f.halo;
  // Über der Fläche: unten der Satz zum Bass (wenn es einen gibt), darüber die Stelle.
  const satz = textVon(uhr.satz);
  const text = textVon(uhr.text);
  const fuss = uhr.y - UHR_ABSTAND;
  if (satz) {
    ctx.font = '600 ' + WORT_PX + 'px ' + WORT_FAMILIE;
    ctx.fillStyle = f.bandSchrift[0] ?? f.schrift;
    ctx.strokeText(satz, uhr.x, fuss);
    ctx.fillText(satz, uhr.x, fuss);
  }
  if (text) {
    const y = satz ? fuss - 20 : fuss;
    ctx.font = '600 ' + UHR_TEXT_PX + 'px ' + familie;
    ctx.fillStyle = f.kopf;
    ctx.strokeText(text, uhr.x, y);
    ctx.fillText(text, uhr.x, y);
  }
}

/** Ein Satz über der Bühne („lädt …“): Text in der Mitte oder an `{x, y}`. */
function zeichneMeldung(ctx, meldung, f, familie, breite, hoehe) {
  const text = typeof meldung === 'string' ? meldung : textVon(meldung?.text);
  if (!text) return;
  const x = Number.isFinite(meldung?.x) ? meldung.x : breite / 2;
  const y = Number.isFinite(meldung?.y) ? meldung.y : hoehe / 2;
  ctx.font = MELDUNG_PX + 'px ' + familie;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.globalAlpha = 1;
  ctx.lineWidth = HALO_PX + 1;
  ctx.strokeStyle = f.halo;
  ctx.fillStyle = f.schrift;
  ctx.strokeText(text, x, y);
  ctx.fillText(text, x, y);
}

/**
 * Zeichnet das Overlay der Bühne neu: erst leeren, dann Beschriftung, Fähnchen, Pfeil, Meldung. Lagen in CSS-Pixeln
 * der Bühne; `dpr` ist das Verhältnis Gerätepixel je CSS-Pixel dieses Canvas.
 *
 * @param {CanvasRenderingContext2D} ctx
 * @param {{etiketten?: Array<{x: number, y: number, text: string, art?: string, ausrichtung?: string, staerke?: number,
 *   band?: number, fett?: boolean}>,
 *   fahnen?: Array<{x: number, y: number, text: string, farbe?: string, schriftfarbe?: string, form?: 'fahne'|'dreieck'}>,
 *   pfeil?: {seite: 'links'|'rechts', text: string, y?: number}|null,
 *   meldung?: string|{text: string, x?: number, y?: number}|null,
 *   uhr?: object|null}} inhalt `uhr` ist die Taktuhr des Stils „Puls“ (`pulsBeschriftung().uhr`)
 * @param {object} farben
 * @param {string} schrift die Schriftfamilie (`--zahl`)
 * @param {number} dpr
 */
export function zeichneOverlay(ctx, inhalt, farben, schrift, dpr) {
  if (!ctx) return;
  const s = zahl(dpr, 1) > 0 ? zahl(dpr, 1) : 1;
  const leinwand = ctx.canvas;
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = 'source-over';
  if (leinwand) ctx.clearRect(0, 0, leinwand.width, leinwand.height);
  const { etiketten, fahnen, pfeil, meldung, uhr } = inhalt ?? {};
  const f = palette(farben);
  const familie = familieAus(schrift);
  const breite = leinwand ? leinwand.width / s : 0;
  const hoehe = leinwand ? leinwand.height / s : 0;
  ctx.setTransform(s, 0, 0, s, 0, 0);
  ctx.lineJoin = 'round';
  ctx.miterLimit = 2;
  zeichneUhr(ctx, uhr, f, familie);
  zeichneEtiketten(ctx, etiketten, f, familie);
  zeichneFahnen(ctx, fahnen, f, familie);
  zeichnePfeil(ctx, pfeil, f, familie, breite, hoehe);
  zeichneMeldung(ctx, meldung, f, familie, breite, hoehe);
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.globalAlpha = 1;
}

// ── Übersicht der Zeitachse ───────────────────────────────────────────────────────────────────────────────────────

function neueLeinwand(w, h) {
  if (typeof OffscreenCanvas === 'function') return new OffscreenCanvas(w, h);
  if (typeof document !== 'undefined' && typeof document.createElement === 'function') {
    const c = document.createElement('canvas');
    c.width = w;
    c.height = h;
    return c;
  }
  return null;
}

/**
 * Die drei Bänder der Strukturkarte: wie hoch jedes höchstens reicht (Anteil der halben Höhe) und wie deckend. Die Mitten
 * reichen bis zur Hälfte: Die Bass-Silhouette (20 dB über die volle Höhe) ragt so genau dann über sie hinaus, wenn der
 * Bass weniger als 10 dB unter seinem lautesten Stück liegt — dieselbe Grenze, ab der `bassVerlauf` „Bass weg“ sagt.
 */
const BAHNEN = Object.freeze([
  Object.freeze({ hoehe: 1, deckung: 1 }),
  Object.freeze({ hoehe: 0.5, deckung: 0.95 }),
  Object.freeze({ hoehe: 0.28, deckung: 0.85 }),
]);

/**
 * Rendert die Trackübersicht einmal in ein Hilfs-Canvas (Gerätepixel `breitePx · dpr` × `hoehePx · dpr`). `hoehen`
 * kommt aus `strukturHoehen` (Mittel je Pixel mit dem Kontrast des Tracks): Wo der Bass geht, fällt die äußere
 * Silhouette zusammen, und man sieht den Break über den ganzen Track. Mit `ziel` wird ein vorhandenes Hilfs-Canvas
 * wiederbenutzt.
 *
 * @param {Float32Array} hoehen `n · 3` (tief, mitte, hoch) je Spalte, 0 … 1
 * @param {number} breitePx CSS-Pixel
 * @param {number} hoehePx CSS-Pixel (die Zeile der Übersicht, `achsenZeilen().uebersicht.h`)
 * @param {Array<string|number[]>} bandFarben die drei Palettenfarben (tief, mitte, hoch)
 * @param {number} dpr
 * @param {HTMLCanvasElement|OffscreenCanvas|null} [ziel]
 * @returns {HTMLCanvasElement|OffscreenCanvas|null}
 */
export function rendereUebersicht(hoehen, breitePx, hoehePx, bandFarben, dpr, ziel = null) {
  const s = zahl(dpr, 1) > 0 ? zahl(dpr, 1) : 1;
  const w = Math.max(1, Math.round(Math.max(0, zahl(breitePx, 1)) * s));
  const h = Math.max(1, Math.round(Math.max(0, zahl(hoehePx, 1)) * s));
  const leinwand = ziel ?? neueLeinwand(w, h);
  if (!leinwand) return null;
  if (leinwand.width !== w) leinwand.width = w;
  if (leinwand.height !== h) leinwand.height = h;
  const g = leinwand.getContext('2d');
  if (!g) return leinwand;
  g.setTransform(1, 0, 0, 1, 0, 0);
  g.globalAlpha = 1;
  g.clearRect(0, 0, w, h);
  const n = hoehen && typeof hoehen.length === 'number' ? Math.floor(hoehen.length / 3) : 0;
  if (n < 1) return leinwand;
  const mitte = h / 2;
  const rand = Math.max(0.5, s / 2);
  const farben = Array.isArray(bandFarben) ? bandFarben : [];
  // Ein Umriss je Band: oben von links nach rechts, unten zurück — eine glatte Silhouette statt einzelner Balken.
  for (let band = 0; band < 3; band++) {
    const bahn = BAHNEN[band];
    const halb = (i) => Math.max(0, hoehen[i * 3 + band]) * bahn.hoehe * (mitte - rand);
    g.beginPath();
    g.moveTo(0, mitte);
    for (let i = 0; i < n; i++) {
      const y = mitte - halb(i);
      g.lineTo(((i + 0.5) * w) / n, y);
    }
    g.lineTo(w, mitte);
    for (let i = n - 1; i >= 0; i--) {
      const y = mitte + halb(i);
      g.lineTo(((i + 0.5) * w) / n, y);
    }
    g.closePath();
    g.globalAlpha = bahn.deckung;
    g.fillStyle = cssFarbe(farben[band], EINFARBIG);
    g.fill();
  }
  g.globalAlpha = 1;
  return leinwand;
}

// ── Zeitachse ─────────────────────────────────────────────────────────────────────────────────────────────────────

/** Eine senkrechte gestrichelte Linie; jeder Strich ist mindestens ein Gerätepixel lang, die Schleife endet immer. */
function strichliert(ctx, x, y0, y1, breite, an, aus) {
  const strich = Math.max(1, an);
  const schritt = strich + Math.max(0, aus);
  for (let y = y0; y < y1; y += schritt) ctx.fillRect(x, y, breite, Math.min(strich, y1 - y));
}

/**
 * Zeichnet die ganze Zeitachse in Gerätepixeln neu (der Aufrufer ruft nur, wenn sich ein Pixel ändert).
 *
 * `plan` in CSS-Pixeln: `{uebersicht, breitePx, hoehePx, kopfPx, klammer: {vonPx, bisPx}, marken: [{px, farbe, text}],
 * cuePx, zielPx, landungPx, loop: {vonPx, bisPx}|null, lineal: [{px, text, lang}], ladestreifen: [{vonPx, bisPx, art}],
 * rasterGewissBisPx}`; jede Lage darf fehlen (`null`). Wahlweise `hinweis` (ein Satz in der Übersicht, etwa wenn sie
 * fehlt).
 *
 * @param {CanvasRenderingContext2D} ctx
 * @param {object} plan
 * @param {object} farben
 * @param {string} schrift
 * @param {number} dpr
 */
export function zeichneZeitachse(ctx, plan, farben, schrift, dpr) {
  if (!ctx || !plan) return;
  const breite = zahl(plan.breitePx, 0);
  const hoehe = zahl(plan.hoehePx, 0);
  if (!(breite > 0 && hoehe > 0)) return;
  const s = zahl(dpr, 1) > 0 ? zahl(dpr, 1) : 1;
  const leinwand = ctx.canvas;
  // Die Bitmap ist die Wahrheit: Ihre Größe kommt aus dem Größen-Cache des Einstiegs, nicht aus der Rundung hier.
  const W = leinwand && leinwand.width > 0 ? leinwand.width : Math.round(breite * s);
  const HG = leinwand && leinwand.height > 0 ? leinwand.height : Math.round(hoehe * s);
  const sx = W / breite;
  const sy = HG / hoehe;
  const X = (px) => Math.round(px * sx);
  const Y = (py) => Math.round(py * sy);
  const f = palette(farben);
  const familie = familieAus(schrift);
  const z = achsenZeilen(hoehe);
  const strich = Math.max(1, Math.round(s));
  const linealUnten = Y(z.lineal.y + z.lineal.h);
  const ueOben = Y(z.uebersicht.y);
  const ueUnten = Y(z.uebersicht.y + z.uebersicht.h);
  const markenOben = Y(z.marken.y);
  const markenUnten = Y(z.marken.y + z.marken.h);
  const ladenOben = Y(z.laden.y);
  const ladenUnten = Y(z.laden.y + z.laden.h);
  const da = (v) => typeof v === 'number' && Number.isFinite(v);

  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = 'source-over';
  ctx.fillStyle = f.grund;
  ctx.fillRect(0, 0, W, HG);

  // Übersicht: das vorgerenderte Bild, sonst die Nulllinie.
  const ueHoehe = ueUnten - ueOben;
  let bildDa = false;
  if (plan.uebersicht && plan.uebersicht.width > 0 && plan.uebersicht.height > 0) {
    try {
      ctx.drawImage(plan.uebersicht, 0, ueOben, W, ueHoehe);
      bildDa = true;
    } catch {
      bildDa = false;
    }
  }
  if (!bildDa) {
    ctx.fillStyle = f.rand;
    ctx.fillRect(0, ueOben + Math.floor((ueHoehe - strich) / 2), W, strich);
  }
  const hinweis = textVon(plan.hinweis);
  if (hinweis) {
    ctx.font = Math.round(ACHSE_SCHRIFT_PX * sy) + 'px ' + familie;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.lineWidth = Math.round(HALO_PX * sy);
    ctx.lineJoin = 'round';
    ctx.strokeStyle = f.grund;
    ctx.fillStyle = f.gedaempft;
    ctx.strokeText(hinweis, W / 2, ueOben + ueHoehe / 2);
    ctx.fillText(hinweis, W / 2, ueOben + ueHoehe / 2);
  }

  // Die Phrasen (jede beschriftete Linealstelle) als leise Linien durch die Übersicht: So liest man ab, in welcher
  // Phrase ein Break beginnt.
  const lineal = Array.isArray(plan.lineal) ? plan.lineal : [];
  if (bildDa) {
    ctx.globalAlpha = 0.28;
    ctx.fillStyle = f.grund;
    for (const t of lineal) {
      if (t && da(t.px) && textVon(t.text) !== '' && t.lang !== false) ctx.fillRect(X(t.px), ueOben, strich, ueHoehe);
    }
    ctx.globalAlpha = 1;
  }

  // Das schon Gespielte links vom Kopf gedämpft: Wo man ist, liest man an der Grenze, nicht nur an einer 2-px-Linie.
  if (bildDa && da(plan.kopfPx) && plan.kopfPx > 0) {
    ctx.globalAlpha = 0.5;
    ctx.fillStyle = f.grund;
    ctx.fillRect(0, ueOben, Math.min(W, X(plan.kopfPx)), ueHoehe);
    ctx.globalAlpha = 1;
  }

  // Schleife: ein Bereich in der Kopffarbe (läuft gerade, wie am Pult), zwei Klammern.
  const loop = plan.loop;
  if (loop && da(loop.vonPx) && da(loop.bisPx) && loop.bisPx > loop.vonPx) {
    const x0 = X(loop.vonPx);
    const x1 = Math.max(x0 + strich, X(loop.bisPx));
    const dick = Math.max(1, Math.round(2 * sx));
    const haken = Math.max(dick + 1, Math.round(4 * sx));
    ctx.globalAlpha = 0.3;
    ctx.fillStyle = f.kopf;
    ctx.fillRect(x0, ueOben, x1 - x0, ueHoehe);
    ctx.globalAlpha = 1;
    ctx.fillStyle = f.kopf;
    ctx.fillRect(x0, ueOben, dick, ueHoehe);
    ctx.fillRect(x0, ueOben, haken, dick);
    ctx.fillRect(x0, ueUnten - dick, haken, dick);
    ctx.fillRect(x1 - dick, ueOben, dick, ueHoehe);
    ctx.fillRect(x1 - haken, ueOben, haken, dick);
    ctx.fillRect(x1 - haken, ueUnten - dick, haken, dick);
  }

  // Klammer der 3D-Sicht über Lineal und Übersicht: zarte Fläche, oben und unten ein Strich.
  const kl = plan.klammer;
  const klammerDa = kl && da(kl.vonPx) && da(kl.bisPx) && kl.bisPx >= kl.vonPx;
  let klX0 = 0;
  let klX1 = 0;
  if (klammerDa) {
    klX0 = X(kl.vonPx);
    klX1 = Math.max(klX0 + strich, X(kl.bisPx));
    ctx.globalAlpha = 0.16;
    ctx.fillStyle = f.schrift;
    ctx.fillRect(klX0, 0, klX1 - klX0, ueUnten);
    ctx.globalAlpha = 0.55;
    ctx.fillRect(klX0, 0, klX1 - klX0, strich);
    ctx.fillRect(klX0, ueUnten - strich, klX1 - klX0, strich);
    ctx.globalAlpha = 1;
  }

  // Lineal: Striche von unten, lange mit Zahl; hinter der Raster-Gewissheit die Striche blasser.
  const gewissBis = zahl(plan.rasterGewissBisPx, Infinity);
  ctx.font = Math.round(ACHSE_SCHRIFT_PX * sy) + 'px ' + familie;
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';
  // Die Zahlen des Lineals stehen erst nach den Kanten der Klammer und der Ziellinie, mit Halo. Nur der
  // Kopf liegt danach noch darüber.
  const linealTexte = [];
  for (const t of lineal) {
    if (!t || !da(t.px)) continue;
    const x = X(t.px);
    const text = textVon(t.text);
    const lang = t.lang === true || (t.lang === undefined && text !== '');
    const laenge = Y(lang ? 7 : 4);
    ctx.globalAlpha = t.px > gewissBis ? 0.6 : 1;
    ctx.fillStyle = f.kante;
    ctx.fillRect(x, linealUnten - laenge, strich, laenge);
    if (text) linealTexte.push({ text, x: x + Math.round(3 * sx), alpha: 1 });
  }
  ctx.globalAlpha = 1;
  ctx.fillStyle = f.rand;
  ctx.fillRect(0, linealUnten, W, strich);
  if (Number.isFinite(gewissBis) && gewissBis > 0 && gewissBis < breite) {
    ctx.fillStyle = f.gedaempft;
    strichliert(ctx, X(gewissBis), 0, linealUnten, strich, Y(2), Y(2));
  }

  // Linien der Marken über die Übersicht: Hotcues, Cue, Landestelle, Ziel.
  const marken = Array.isArray(plan.marken) ? plan.marken.filter((m) => m && da(m.px)) : [];
  for (const m of marken) {
    ctx.globalAlpha = 0.85;
    ctx.fillStyle = cssFarbe(m.farbe, f.schrift);
    ctx.fillRect(X(m.px), ueOben, strich, markenOben + Y(2) - ueOben);
  }
  if (da(plan.cuePx)) {
    ctx.globalAlpha = 0.5;
    ctx.fillStyle = f.schrift;
    ctx.fillRect(X(plan.cuePx), ueOben, strich, markenOben + Y(2) - ueOben);
  }
  if (da(plan.landungPx)) {
    ctx.globalAlpha = 0.45;
    ctx.fillStyle = f.ziel;
    ctx.fillRect(X(plan.landungPx), ueOben, strich, ueHoehe);
  }
  ctx.globalAlpha = 1;
  if (da(plan.zielPx)) {
    ctx.fillStyle = f.ziel;
    strichliert(ctx, X(plan.zielPx), 0, markenOben + Y(2), Math.max(strich, Math.round(1.5 * sx)), Y(3), Y(2));
  }

  // Kanten der Klammer: die Griffe, an denen ein Zug die Spanne ändert.
  if (klammerDa) {
    const dick = Math.max(2, Math.round(2 * sx));
    ctx.globalAlpha = 0.85;
    ctx.fillStyle = f.schrift;
    ctx.fillRect(klX0, 0, dick, ueUnten);
    ctx.fillRect(klX1 - dick, 0, dick, ueUnten);
    ctx.globalAlpha = 1;
  }

  // Die Zahlen des Lineals über Klammer und Ziellinie, mit Halo im Displaygrund.
  ctx.font = Math.round(ACHSE_SCHRIFT_PX * sy) + 'px ' + familie;
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';
  ctx.lineJoin = 'round';
  ctx.lineWidth = Math.max(1, Math.round(HALO_PX * sy));
  ctx.strokeStyle = f.grund;
  const linealY = Y(z.lineal.y + 6.5);
  for (const t of linealTexte) {
    ctx.globalAlpha = t.alpha;
    ctx.strokeText(t.text, t.x, linealY);
    ctx.fillStyle = f.schrift;
    ctx.fillText(t.text, t.x, linealY);
  }
  ctx.globalAlpha = 1;

  // Markenzeile: Fähnchen mit Nummer (Hotcues) und „C“ (Cue); am rechten Rand klappt ein Fähnchen nach links. Das
  // Ziel trägt seine Raute oben im Lineal (wie der Kopf seine Spitze), damit es kein Fähnchen verdeckt.
  ctx.font = Math.round(ACHSE_SCHRIFT_PX * sy) + 'px ' + familie;
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';
  const fahneOben = Y(z.marken.y + 1.5);
  const fahneH = Math.max(1, Y(z.marken.y + 14.5) - fahneOben);
  const rand = Math.max(1, Math.round(3 * sx));
  const fahne = (px, text, farbe) => {
    const x = X(px);
    const tb = text ? ctx.measureText(text).width : 0;
    const w = Math.max(Math.round(8 * sx), Math.ceil(tb + 2 * rand));
    const links = x + w > W ? x - w + strich : x;
    ctx.fillStyle = farbe;
    ctx.fillRect(links, fahneOben, w, fahneH);
    if (text) {
      ctx.fillStyle = kontrastSchrift(farbe);
      ctx.fillText(text, links + rand, fahneOben + fahneH / 2 + 0.5);
    }
  };
  if (da(plan.cuePx)) fahne(plan.cuePx, 'C', f.gedaempft);
  for (const m of [...marken].sort((a, b) => a.px - b.px)) fahne(m.px, textVon(m.text), cssFarbe(m.farbe, f.schrift));
  if (da(plan.zielPx)) {
    const x = X(plan.zielPx);
    const r = Math.max(3, Math.round(5 * sx));
    const ym = r + Math.round(1 * sy);
    ctx.lineWidth = Math.max(1, Math.round(2 * sx));
    ctx.strokeStyle = f.grund;
    ctx.fillStyle = f.ziel;
    ctx.beginPath();
    ctx.moveTo(x, ym - r);
    ctx.lineTo(x + r, ym);
    ctx.lineTo(x, ym + r);
    ctx.lineTo(x - r, ym);
    ctx.closePath();
    ctx.stroke();
    ctx.fill();
  }

  // Ladestreifen: fehlt (Rand), lädt (Kopffarbe), nicht lesbar (rot). Was da ist, bleibt leise in der Randfarbe.
  ctx.globalAlpha = 1;
  ctx.fillStyle = f.rand;
  ctx.fillRect(0, ladenOben + Math.floor((ladenUnten - ladenOben - strich) / 2), W, strich);
  const laden = Array.isArray(plan.ladestreifen) ? plan.ladestreifen : [];
  for (const seg of laden) {
    if (!seg || !da(seg.vonPx) || !da(seg.bisPx) || seg.art === 'da') continue;
    const x0 = X(seg.vonPx);
    const x1 = Math.max(x0 + 1, X(seg.bisPx));
    ctx.fillStyle = seg.art === 'laedt' ? f.kopf : seg.art === 'kaputt' ? f.schlecht : f.rand;
    ctx.fillRect(x0, ladenOben, x1 - x0, ladenUnten - ladenOben);
  }

  // Der Kopf zuletzt, über allem: ein Strich durch alle Zeilen und eine Spitze oben.
  if (da(plan.kopfPx)) {
    const x = X(plan.kopfPx);
    const dick = Math.max(2, Math.round(2 * sx));
    const b = Math.max(4, Math.round(7 * sx));
    const h = Math.max(3, Math.round(5 * sy));
    ctx.fillStyle = f.kopf;
    ctx.fillRect(x - Math.floor(dick / 2), 0, dick, ladenUnten);
    ctx.beginPath();
    ctx.moveTo(x - b / 2, 0);
    ctx.lineTo(x + b / 2, 0);
    ctx.lineTo(x, h);
    ctx.closePath();
    ctx.fill();
  }
  ctx.globalAlpha = 1;
}
