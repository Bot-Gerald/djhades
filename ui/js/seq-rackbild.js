/**
 * Das Bild des Spurenrasters: Schritte, Notenbilder, Geräteklammern, Pegelbalken und die Aufhellung im Lauf.
 *
 * Zwei Leinwände liegen über dem gebauten Zeilenband und rollen mit ihm: `bild` trägt die Spuren und wird nur dort neu gemalt, wo
 * sich eine Zeile geändert hat; `glut` trägt, was gerade klingt: rechts die Aufhellung der Noten, links auf der Bahn des Faders den
 * Pegel, den die Engine misst. Im Stand ist sie leer.
 */
import { faderAnteil, pegelAnteil, pegelFall } from './seq-mixer-modell.js';
import { chanceVon, hatZufall, strichLaenge } from './noten-wurf.js';
import { notenFarbe } from './seq-geraete-rack.js';
import { fahrtY, form, imBild, stellungBei } from './rack-fahrt.js';

/** Die Höhe einer flachen Zeile; eine hohe sagt ihre eigene. */
export const ZEILE_PX = 24;
/** Eine Trommelzeile: Alle Lichter stehen auf einer Grundlinie, das höchste sitzt mittig. In einer hohen Zeile wächst es viel
 * langsamer als sie, sonst stünden dort Klötze. */
const LICHT_MIN = 4, lichtMax = h => 17.5 + (h - ZEILE_PX) * 0.3, grundlinie = h => 20.5 + (h - ZEILE_PX) * 0.65;
/** Die Luft über und unter dem Feld, in dem die Tonhöhen liegen. */
const TON_OBEN = 4, TON_UNTEN = 3.5;
/** Drei Stufen des Anschlags: leise bis 75, Akzent ab 120, dazwischen normal. */
export const LEISE_BIS = 75, AKZENT_AB = 120;
/** Wie stark das Raster steht: die zwei Felder im Wechsel der Schläge und die Linien darauf. */
export const RILLE = Object.freeze({hell: [0.022, 0.045], dunkel: [0.015, 0.03]}), LINIE = Object.freeze({takt: 0.32, schlag: 0.14, schritt: 0.06});
/** Die Fahrt hinter den Noten: wie kräftig ihre Linie und die Fläche darunter stehen; `aus`: ausgeschaltet. */
export const FAHRT = Object.freeze({linie: 0.8, flaeche: 0.1, aus: 0.5});
/** Ihr Zeichen im Kopf, in Pixeln: so breit wie der Knopf darüber, den Weg des Reglers darin so hoch. */
const ZEICHEN_B = 18, ZEICHEN_H = 12;
/** Eine Perle im Lauf: ihr Radius, der Ring aus Papier darum und die Breite ihrer Leinwand. */
const PERLE = 3.25, PERLE_RING = 1.75;
export const PERLEN_B = 12;
export const anschlagStufe = v => v >= AKZENT_AB ? 'akzent' : v <= LEISE_BIS ? 'leise' : 'normal';
/** Die Höhe eines Trommellichts über der Grundlinie: auch der leiseste Schlag bleibt zu sehen. */
export const lichtHoehe = (v, h = ZEILE_PX) => LICHT_MIN + (lichtMax(h) - LICHT_MIN) * Math.pow(Math.max(0, Math.min(127, v)) / 127, 1.15);

const spurNoten = new WeakMap();
/** Die Noten je Spur, einmal je unveränderlicher Notenliste sortiert. */
export function notenJeSpur(noten, spurId) {
  let karte = spurNoten.get(noten);
  if (!karte) {
    karte = new Map(); spurNoten.set(noten, karte);
    for (const n of noten) { const l = karte.get(n.trackId); if (l) l.push(n); else karte.set(n.trackId, [n]); }
    for (const l of karte.values()) l.sort((a, b) => a.schritt - b.schritt || a.pitch - b.pitch);
  }
  return karte.get(spurId) ?? LEER;
}
const LEER = Object.freeze([]);

/** Der Tonumfang einer Spur für ihr Notenbild: mindestens eine große Terz, damit ein einzelner Ton mittig und kräftig steht. */
export function tonumfang(noten) {
  let tief = Infinity, hoch = -Infinity;
  for (const n of noten) { if (n.pitch < tief) tief = n.pitch; if (n.pitch > hoch) hoch = n.pitch; }
  if (tief > hoch) return {tief: 36, hoch: 43};
  const fehlt = 4 - (hoch - tief);
  return fehlt > 0 ? {tief: tief - Math.floor(fehlt / 2), hoch: hoch + Math.ceil(fehlt / 2)} : {tief, hoch};
}

/** Wie hoch die Tonbalken einer Spur stehen: eine einstimmige Linie kräftig, ein Akkord nur so weit, dass zwischen seinen
 * engsten Tönen ein Pixel frei bleibt (`eng`). In einer hohen Zeile wächst der Balken nur um die Hälfte: Der Platz gehört
 * der Tonhöhe, damit man die Melodie liest. */
function tonDicke(noten, {tief, hoch}, h) {
  const weite = hoch - tief, mehr = (h - ZEILE_PX) / ZEILE_PX;
  let eng = Infinity;
  for (let i = 1; i < noten.length; i++) {
    const ab = noten[i].pitch - noten[i - 1].pitch;
    if (ab > 0 && ab < eng && noten[i].schritt - noten[i - 1].schritt < 0.01) eng = ab;
  }
  const dicke = Math.max(6 + 2 * mehr, Math.min(8 + 5 * mehr, (92 + 40 * mehr) / (weite + 1))), teil = eng / weite;
  return eng === Infinity ? {dicke, eng: false} : {dicke: Math.max(2.5, Math.min(dicke, ((h - TON_UNTEN - TON_OBEN) * teil - 1) / (1 + teil))), eng: true};
}

/** Lage und Stufe jeder sichtbaren Note einer Zeile in Pixeln, `x` ab dem ersten gezeigten Schritt. Unter zehn Pixeln je
 * Schritt (Zoom) schrumpft auch die Luft zwischen den Noten, damit zwei nicht verschmelzen. Trommeln stehen als
 * Licht auf der Grundlinie (Höhe = Anschlag), Tonspuren als Balken auf ihrer Tonhöhe (Länge = Dauer). */
export function notenLage(noten, {start, spalten, breite, melodisch, h: zeile = ZEILE_PX}) {
  const ende = start + spalten, lagen = [];
  const umfang = melodisch ? tonumfang(noten) : null, {dicke, eng} = umfang ? tonDicke(noten, umfang, zeile) : {dicke: 0, eng: false};
  // Ein Halbton ist höchstens fünf Pixel hoch: Eine Linie aus zwei, drei Tönen steht mittig, statt an den Rändern zu kleben.
  const frei = zeile - TON_UNTEN - TON_OBEN - dicke, weg = umfang ? Math.min(frei, 5 * (umfang.hoch - umfang.tief)) : 0;
  const tonY = pitch => TON_OBEN + (frei - weg) / 2 + (umfang.hoch - pitch) / Math.max(1, umfang.hoch - umfang.tief) * weg;
  for (let i = 0; i < noten.length; i++) {
    const n = noten[i];
    if (n.schritt >= ende || n.schritt + n.dauer <= start) continue;
    const x = (n.schritt - start) * breite, stufe = anschlagStufe(n.velocity);
    if (!melodisch) {
      if (n.schritt < start) continue;
      const h = lichtHoehe(n.velocity, zeile);
      lagen.push({note: n, x: x + Math.min(1.5, breite * 0.15), y: grundlinie(zeile) - h, b: Math.max(Math.min(4, breite * 0.7), breite - 3), h, stufe, gleitet: null});
      continue;
    }
    const xa = Math.max(0, x), xe = Math.min(spalten * breite, x + n.dauer * breite);
    const y = tonY(n.pitch);
    const naechste = noten[i + 1];
    // Eine Bindelinie nur zu einem Ton, der später und im Bild beginnt: Akkordtöne binden nicht, und vor dem Bild liegen die Namen.
    const gleitet = naechste && naechste.pitch !== n.pitch && n.schritt + n.dauer > naechste.schritt + 1e-9
      && naechste.schritt > n.schritt + 1e-9 && naechste.schritt >= start && naechste.schritt < ende
      ? {x: (naechste.schritt - start) * breite, y: tonY(naechste.pitch)} : null;
    lagen.push({note: n, x: xa + Math.min(1, breite * 0.1), y, b: Math.max(Math.min(3, breite * 0.8), xe - xa - Math.min(2, breite * 0.2)), h: dicke, eng, stufe, gleitet});
  }
  return lagen;
}

/** Wo eine neue Note stünde: genau dort, wo sie nach dem Klick steht, denn ihr Ton kann den Umfang der Spur weiten. */
export function neueLage(noten, neu, sicht) {
  return notenLage([...noten.filter(n => n.schritt < neu.schritt), neu, ...noten.filter(n => n.schritt >= neu.schritt)], sicht).find(l => l.note === neu);
}

/** Der Fingerabdruck eines Geräts: jede Spur, die im Muster spielt, eine Bahn, jede Note ein Strich mitten darin. Leere Stimmen
 * nehmen keinen Platz weg; spielt nur eine, steht sie da wie eine Trommelzeile, ihre Höhe sagt den Anschlag. */
export function fingerabdruck(noten, alleIds, {start, spalten, breite, h: zeile = ZEILE_PX, punkt = 1}) {
  const spurIds = alleIds.filter(id => notenJeSpur(noten, id).length > 0);
  // Zwischen zwei Bahnen bleibt ein Bildpunkt frei (`punkt`), in breiten mehr. Bei sehr vielen berühren sie sich eher, als dass ein
  // Schlag zum Haarstrich wird.
  const bahnen = spurIds.length, rand = bahnen > 4 ? 2 : 3, hoehe = (zeile - 2 * rand) / Math.max(1, bahnen), striche = [];
  const strich = Math.max(2 * punkt, hoehe - Math.max(punkt, Math.min(3, hoehe * 0.2)));
  spurIds.forEach((id, nr) => {
    for (const n of notenJeSpur(noten, id)) {
      if (n.schritt >= start + spalten || n.schritt < start) continue;
      const h = bahnen > 1 ? strich : lichtHoehe(n.velocity, zeile);
      striche.push({note: n, x: (n.schritt - start) * breite + Math.min(2, breite * 0.15), y: bahnen > 1 ? rand + nr * hoehe + (hoehe - h) / 2 : grundlinie(zeile) - h,
        b: Math.max(Math.min(3, breite * 0.7), Math.min(breite, n.dauer * breite) - Math.min(4, breite * 0.3)), h, eng: bahnen > 1, v: n.velocity / 127});
    }
  });
  return striche;
}

/** `#rrggbb` oder `rgb(...)` zu drei Zahlen; Unlesbares wird Grau. */
export function farbZahlen(text) {
  const t = String(text ?? '').trim();
  if (/^#[\da-f]{6}$/i.test(t)) return [1, 3, 5].map(i => parseInt(t.slice(i, i + 2), 16));
  if (/^#[\da-f]{3}$/i.test(t)) return [1, 2, 3].map(i => parseInt(t[i] + t[i], 16));
  const m = t.match(/[\d.]+/g);
  return m && m.length >= 3 ? m.slice(0, 3).map(Number) : [150, 160, 172];
}
const WEISS = Object.freeze([255, 255, 255]);
const rgba = (c, a) => `rgba(${c[0]},${c[1]},${c[2]},${a})`;
const mische = (a, b, t) => a.map((v, i) => Math.round(v + (b[i] - v) * t));

/** Ein Licht: springt mit dem Anschlag auf und verglimmt. Solange die Note klingt, hält es einen Teil. */
export function lichtKraft(licht, jetzt) {
  const seit = Math.max(0, jetzt - licht.t0);
  if (licht.haelt) return 0.5 + 0.5 * Math.exp(-seit / 130);
  const los = Math.max(0, jetzt - licht.los);
  return (0.5 + 0.5 * Math.exp(-(licht.los - licht.t0) / 130)) * Math.exp(-los / 115);
}
/** Unter dieser Kraft ist ein Licht aus. */
export const LICHT_AUS = 0.02;
/** Unter diesem Pegel (−60 dBFS) steht kein Ausschlag. */
const PEGEL_AUS = 0.001;

/** Der Maler. `bild`, `glut` und `perlen` sind Leinwände; ohne 2D-Kontext (Modellproben) rechnet er nur. */
export function erstelleRackbild({bild, glut, perlen = null, stil = null}) {
  const cb = bild.getContext?.('2d') ?? null, cg = glut.getContext?.('2d') ?? null, cp = perlen?.getContext?.('2d') ?? null;
  const farben = new Map(), mischungen = new Map();
  let dichte = 1, breitePx = 0, hoehePx = 0, hell = false, stand = [];
  let sichtMarke = '';
  let glutVoll = false;
  /** Der Ausschlag je Zeile: wem er gehört, sein Wert (linear) und seine gemalte Länge in Gerätepixeln. */
  let ausschlag = [];
  /** Je Zeile, ob ihre Fahrt hinter den Noten steht; daraus die Zeilen mit einer Perle und deren Höhen in Gerätepixeln, wie sie gemalt sind;
   * `null`: Sie müssen neu gemalt werden, auch wenn keine mehr da ist. */
  let linien = [], faehrt = [], perlenStand = null;
  function glutLeeren() { cg?.clearRect(0, 0, breitePx, hoehePx); glutVoll = false; ausschlag = []; }

  function thema(istHell) {
    if (istHell === hell && farben.size) return false;
    hell = istHell; farben.clear(); mischungen.clear(); kanten.clear(); stand = []; perlenStand = null; glutLeeren(); return true;
  }
  /** Die Farbe eines Tokens als Zahlen, eine Spur in ihrem Ton (`notenFarbe`); einmal je Thema gelesen. */
  function farbe(token) {
    let c = farben.get(token);
    if (!c) { c = farbZahlen(stil?.()?.getPropertyValue?.(`--${notenFarbe(token)}`)); farben.set(token, c); }
    return c;
  }
  /** Größe und Auflösung; eine neue Größe leert die Leinwand und damit den gemerkten Stand. */
  function groesse(breite, hoehe) {
    const d = Math.min(3, globalThis.devicePixelRatio || 1);
    if (breite === breitePx && hoehe === hoehePx && d === dichte) return false;
    breitePx = breite; hoehePx = hoehe; dichte = d; stand = []; ausschlag = []; glutVoll = false;
    for (const l of [bild, glut]) {
      l.width = Math.max(1, Math.round(breite * d)); l.height = Math.max(1, Math.round(hoehe * d));
      l.style.width = `${breite}px`; l.style.height = `${hoehe}px`;
    }
    cb?.setTransform(d, 0, 0, d, 0, 0); cg?.setTransform(d, 0, 0, d, 0, 0);
    if (cp) { perlen.width = Math.round(PERLEN_B * d); perlen.height = bild.height; perlen.style.height = `${hoehe}px`; cp.setTransform(d, 0, 0, d, 0, 0); perlenStand = null; }
    return true;
  }

  /** Auf ganze Gerätepixel: Nur dort steht eine Kante scharf, auch bei 125 %. */
  const rast = v => Math.round(v * dichte) / dichte;
  /** Eine Farbe, deckend gemischt: `a` sagt, wie weit sie über dem Grund steht. Zwei Noten übereinander werden so nie dunkler. */
  const satt = (f, a) => {
    const nr = Math.round(a * 200); let je = mischungen.get(f); if (!je) mischungen.set(f, je = []);
    return je[nr] ??= rgba(mische(farbe(hell ? 'karte' : 'grund'), f, nr / 200), 1);
  };
  const rund = (c, x, y, b, h, r) => { c.beginPath(); if (c.roundRect) c.roundRect(x, y, b, h, Math.min(r, b / 2, h / 2)); else c.rect(x, y, b, h); };

  /** Die Rille einer Spur: Vierergruppen als Hauch, darin feine Linien für Sechzehntel, Schlag und Takt. Sie ist nie lauter als
   * eine Note. Ohne eine Note im Muster tritt sie zurück; die gewählte Spur liegt heller als das Blatt. */
  function rille(c, y, m, z) {
    const w = hell ? [40, 36, 28] : [255, 248, 235], x0 = m.kopf, teil = m.breite < 5 ? 16 : 4, kraft = z.leer && !z.gewaehlt ? 0.45 : z.aus ? 0.6 : 1;
    const eins = Math.max(1, Math.round(dichte)) / dichte, ort = s => rast(x0 + s * m.breite);
    // Weit herausgezoomt wechseln die Takte statt der Schläge: Streifen unter zwanzig Pixeln flimmern.
    for (let s = 0; s < m.spalten; s += teil) {
      const x = ort(s);
      c.fillStyle = rgba(w, RILLE[hell ? 'hell' : 'dunkel'][((m.start + s) / teil) % 2 ? 0 : 1] * kraft);
      c.fillRect(x, y, ort(Math.min(m.spalten, s + teil)) - x, z.h - eins);
    }
    if (z.gewaehlt) {
      c.fillStyle = hell ? 'rgba(255,255,255,0.5)' : rgba(farbe('signal'), 0.075); c.fillRect(x0, y, m.spalten * m.breite, z.h - eins);
    }
    // Je Art eine Farbe und ein Durchgang: Die Farbe zu setzen kostet mehr als der Strich.
    for (const [art, weite, gilt] of [['schritt', 14, s => s % 4 !== 0], ['schlag', 5, s => s % 4 === 0 && s % 16 !== 0], ['takt', 0, s => s % 16 === 0]]) {
      if (m.breite < weite) continue;
      c.fillStyle = rgba(w, LINIE[art] * (hell ? 1 : 0.6) * (z.leer && !z.gewaehlt ? 0.7 : 1));
      for (let s = 0; s < m.spalten; s++) if (gilt(m.start + s)) c.fillRect(ort(s), y, eins, z.h);
    }
  }

  /** Zieht eine Kurve durch `ecken` (`x`, `y` abwechselnd) und füllt darunter bis `unten`; ohne `flaeche` nur die Linie. */
  function kurve(c, ecken, unten, dick, linie, flaeche) {
    const zieh = () => { c.beginPath(); c.moveTo(ecken[0], ecken[1]); for (let i = 2; i < ecken.length; i += 2) c.lineTo(ecken[i], ecken[i + 1]); };
    if (flaeche) { zieh(); c.lineTo(ecken[ecken.length - 2], unten); c.lineTo(ecken[0], unten); c.closePath(); c.fillStyle = flaeche; c.fill(); }
    zieh(); c.lineJoin = 'round'; c.lineWidth = dick; c.strokeStyle = linie; c.stroke();
  }
  /** Steht die Fahrt auch hinter den Noten? Wo im Bild keine der Spur steht, hört sie niemand; dort bleibt die Zeile ruhig, außer die
   * Spur ist gewählt oder das ganze Muster noch leer. */
  const zeigtLinie = (z, m) => !!z.fahrt && (z.gewaehlt || (z.noten.length ? lagenVon(z, m).length > 0 : !z.leer));
  /**
   * Die Hauptfahrt der Spur. In der Zeile derselbe Verlauf unter den Takten, die zu sehen sind: eine feine Linie, darunter ein Hauch ihrer
   * Farbe. Ausgeschaltet ist sie gestrichelt und ohne Fläche.
   */
  function malFahrt(c, y, m, z, f, kraft, linie) {
    const {zug, bis, an, zeichen: reicht = bis} = z.fahrt, fein = Math.max(1, Math.round(dichte)) / dichte, unter = y + (z.h + ZEICHEN_H) / 2 - 0.5, weit = ZEICHEN_B - 3;
    const zeichen = form(zug, reicht, Math.round(weit * dichte)).map((v, i) => (i % 2 ? unter - ZEICHEN_H * v : m.zeichen + 1.5 + weit * v));
    kurve(c, zeichen, unter + 1, 1.5, rgba(f, an ? kraft : 0.5 * kraft), an ? rgba(f, 0.2 * kraft) : null);
    if (!linie) return;
    const e = imBild(zug, m.start, Math.min(m.start + m.spalten, bis)); if (!e.length) return;
    // Eine waagerechte Strecke sitzt auf Gerätepixeln, sonst wäre sie unscharf.
    const eben = i => e[i] === e[i - 2] || e[i] === e[i + 2];
    const ecken = e.map((v, i) => (i % 2 ? (eben(i) ? rast(y + fahrtY(v, z.h) - fein / 2) + fein / 2 : y + fahrtY(v, z.h)) : m.kopf + (v - m.start) * m.breite));
    if (!an) c.setLineDash([3, 3]);
    kurve(c, ecken, y + z.h - 1 / dichte, fein, rgba(f, (an ? FAHRT.linie : FAHRT.aus) * kraft), an ? rgba(f, FAHRT.flaeche * kraft) : null);
    if (!an) c.setLineDash([]);
  }

  function malZeile(z, m, linie) {
    const c = cb, y = z.y, f = farbe(z.farbe), kraft = z.aus ? 0.3 : z.leer && !z.gewaehlt ? 0.4 : 1;
    c.clearRect(0, y, breitePx, z.h);
    // Der Kopf ist neutral: ein Gerätekopf liegt eine Stufe höher, die gewählte Spur zwei.
    const w = hell ? [40, 36, 28] : [255, 248, 235];
    if (z.gewaehlt) { c.fillStyle = hell ? 'rgba(255,255,255,0.62)' : rgba(w, 0.15); c.fillRect(0, y, m.kopf - 2, z.h - 1); }
    else if (z.gruppe) { c.fillStyle = rgba(w, 0.045); c.fillRect(0, y, m.kopf - 2, z.h - 1); }
    klammer(c, y, z, f);
    rille(c, y, m, z);
    if (z.fahrt) malFahrt(c, y, m, z, f, kraft, linie);
    // Der Pegel als Balken mit Griff.
    const p = m.pegel, py = Math.floor(y + z.h / 2) - 1, anteil = Math.max(0, Math.min(1, z.pegel));
    c.fillStyle = hell ? 'rgba(40,36,28,0.2)' : 'rgba(0,0,0,0.6)'; c.fillRect(p.x, py, p.b, 2);
    if (anteil > 0) {
      c.fillStyle = rgba(hell ? [70, 66, 58] : [172, 167, 154], 0.75 * kraft); c.fillRect(p.x, py, Math.max(2, p.b * anteil), 2);
      c.fillStyle = rgba(hell ? [40, 36, 28] : [222, 216, 200], kraft);
      c.fillRect(Math.round(p.x + Math.max(2, p.b * anteil)) - 2, py - 4, 3, 10);
    }
    if (z.gruppe) { malGruppe(c, y, z, m, f); return; }
    const lagen = lagenVon(z, m);
    // Was ein Griff unter der letzten Spur hier hinsetzen würde: nur Umrisse, damit niemand sie für Noten hält.
    if (z.geist?.length) {
      c.strokeStyle = rgba(f, hell ? 0.6 : 0.5); c.lineWidth = 1;
      for (const l of notenLage(z.geist, m.sicht(z))) { rund(c, m.kopf + l.x + 0.5, y + l.y + 0.5, Math.max(2, l.b - 1), Math.max(2, l.h - 1), 1.5); c.stroke(); }
    }
    for (const l of lagen) malNote(c, y, l, z, m, f, kraft);
  }

  /**
   * Eine Note, die eine Runde auslassen kann: nur angelegt und gestrichelt wie in der Rolle; eine schmale ist selbst der
   * gestrichelte Strich.
   */
  function malLose(c, x, y, l, f, rand, kraft) {
    const note = l.note.original, s = strichLaenge(chanceVon(note), note.runde?.b);
    c.fillStyle = rgba(f, 0.3 * kraft); rund(c, x, y, l.b, l.h, 1.5); c.fill();
    if (l.b < 8) { c.fillStyle = rgba(rand, 0.9 * kraft); for (let h = 0; h < l.h; h += 6) c.fillRect(x, y + h, l.b, Math.min(s, l.h - h)); return; }
    c.strokeStyle = rgba(rand, 0.9 * kraft); c.lineWidth = 1; c.setLineDash([s, 6 - s]);
    rund(c, x + 0.5, y + 0.5, l.b - 1, Math.max(1, l.h - 1), 1.5); c.stroke(); c.setLineDash([]);
  }

  /** Die Farbe am Anfang einer Note: hell eine Stufe tiefer, auf dem Glas eine höher. */
  const kanten = new Map(), kanteVon = f => { let k = kanten.get(f); if (!k) kanten.set(f, k = hell ? mische(f, [0, 0, 0], 0.25) : mische(f, WEISS, 0.55)); return k; };
  /** Wo eine Note auf der Leinwand steht: alle vier Kanten auf Gerätepixeln. */
  function ort(l, y, m) {
    const x = rast(m.kopf + l.x), oben = rast(y + l.y);
    return {x, oben, b: Math.max(1 / dichte, rast(m.kopf + l.x + l.b) - x), h: Math.max(1 / dichte, l.eng ? Math.floor(l.h * dichte) / dichte : rast(l.h))};
  }

  function malNote(c, y, l, z, m, f, kraft) {
    const {x, oben, b, h} = ort(l, y, m), v = l.note.velocity / 127;
    const kante = kanteVon(f);
    if (z.melodisch) {
      if (l.gleitet) {
        const zx = m.kopf + l.gleitet.x, zy = y + l.gleitet.y + l.h / 2, vx = Math.max(x + 2, zx - m.breite * 0.55);
        c.strokeStyle = rgba(f, 0.75 * kraft); c.lineWidth = 1.6; c.beginPath(); c.moveTo(vx, oben + h / 2);
        c.bezierCurveTo(zx - 2, oben + h / 2, vx + 4, zy, zx + 2, zy); c.stroke();
      }
      if (hatZufall(l.note.original)) { malLose(c, x, oben, {...l, b, h}, f, kante, kraft); return; }
      c.fillStyle = satt(f, (0.72 + 0.28 * v) * kraft); c.fillRect(x, oben, b, h);
      c.fillStyle = satt(kante, (l.stufe === 'akzent' ? 1 : 0.6 + 0.4 * v) * kraft); c.fillRect(x, oben, Math.min(b, rast(2)), h);
      return;
    }
    const leise = l.stufe === 'leise';
    if (hatZufall(l.note.original)) malLose(c, x, oben, {...l, b, h}, f, kante, kraft);
    else { c.fillStyle = satt(f, (leise ? 0.72 : 0.95) * kraft); rund(c, x, oben, b, h, 1.5); c.fill(); }
    if (l.stufe === 'akzent') { c.fillStyle = satt(kante, kraft); c.fillRect(x, oben, b, rast(2)); }
    // Eine Note neben dem Schritt oder länger als er: ein Faden zeigt, wie weit sie klingt.
    const rest = (l.note.dauer - 1) * m.breite;
    if (rest > 2) { c.fillStyle = satt(f, 0.5 * kraft); c.fillRect(x + b, oben + h - rast(2), rast(Math.min(rest, m.kopf + m.spalten * m.breite - x - b)), rast(2)); }
  }

  /** Die farbige Klammer eines Geräts läuft am linken Rand über seine Spuren. */
  function klammer(c, y, z, f) {
    if (!z.klammer) return;
    // Ein gerader Streifen über alle Spuren des Geräts, oben und unten ein Pixel Luft.
    const auf = z.klammer === 'allein' || z.klammer === 'anfang' ? 1 : 0, ab = z.klammer === 'allein' || z.klammer === 'ende' ? 2 : 0;
    c.fillStyle = rgba(f, 1); c.fillRect(0, y + auf, 3, z.h - auf - ab);
  }

  function malGruppe(c, y, z, m, f) {
    if (!z.zu) return;
    // Auch ein zugeklapptes Gerät zeigt, was ein Griff hier hinsetzen würde: Kick, Snare und HiHat stecken meist in einem.
    if (z.geist?.length) {
      c.strokeStyle = rgba(f, hell ? 0.6 : 0.5); c.lineWidth = 1;
      for (const s of fingerabdruck(z.geist, z.spurIds, m.sicht(z))) { rund(c, m.kopf + s.x + 0.5, y + s.y + 0.5, Math.max(2, s.b - 1), Math.max(2, s.h - 1), 1); c.stroke(); }
    }
    for (const s of lagenVon(z, m)) {
      const {x, oben, b, h} = ort(s, y, m);
      c.fillStyle = satt(f, (0.65 + 0.35 * s.v) * (z.aus ? 0.4 : 1)); rund(c, x, oben, b, h, 1.5); c.fill();
    }
  }

  const gleich = (a, b) => a === b || (Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((v, i) => v === b[i]));

  /** Was `notenLage` und `fingerabdruck` von einer Zeile wissen müssen. */
  const sichtVon = m => z => ({start: m.start, spalten: m.spalten, breite: m.breite, melodisch: z.melodisch, h: z.h, punkt: 1 / dichte});

  /**
   * Malt die Zeilen, deren Stand sich geändert hat. Sie liegen lückenlos untereinander, jede so hoch, wie ihr `h` sagt. `m`: `{kopf, breite,
   * spalten, start, pegel:{x,b}, zeichen}`; `zeichen` ist der linke Rand des Fahrtzeichens.
   */
  function zeichne(zeilen, m) {
    let unten = 0;
    for (const z of zeilen) { z.h ??= ZEILE_PX; z.y = unten; unten += z.h; }
    m.sicht = sichtVon(m);
    const marke = `${m.kopf}|${m.breite}|${m.spalten}|${m.start}|${m.pegel.x}|${m.pegel.b}|${m.zeichen}|${zeilen.map(z => z.h).join()}`;
    if (marke !== sichtMarke) { sichtMarke = marke; stand = []; glutLeeren(); }
    let gemalt = 0;
    zeilen.forEach((z, nr) => {
      const neu = [z.schluessel, z.farbe, z.gewaehlt, z.aus, z.pegel, z.melodisch, z.klammer, z.zu, z.leer, z.noten, z.geist ?? null, z.fahrt ?? null], alt = stand[nr];
      if (alt && neu.every((w, i) => gleich(w, alt[i]))) return;
      stand[nr] = neu; gemalt++; linien[nr] = zeigtLinie(z, m); if (cb) malZeile(z, m, linien[nr]);
    });
    stand.length = zeilen.length;
    // Solange die Hand malt, klingt noch die alte Fahrt: Die Linie geht mit, eine Perle darauf wäre gelogen. So hält es auch die Nadel im Reiter.
    faehrt = zeilen.filter((z, nr) => linien[nr] && z.fahrt.an && !z.fahrt.malt && !z.aus);
    if (gemalt) perlenStand = null;
    return gemalt;
  }

  /** Die Noten einer Zeile an ihrem Ort, einmal je Notenliste und Sicht gerechnet, für das Bild wie für die Glut. */
  const gemerkt = new WeakMap();
  function merkeLage(z, m) {
    const marke = `${m.start}|${m.spalten}|${m.breite}|${z.h}|${dichte}|${z.melodisch}|${z.gruppe}`, alt = gemerkt.get(z.noten);
    if (alt?.marke === marke) return alt;
    const neu = {marke, lagen: z.gruppe ? fingerabdruck(z.alle, z.spurIds, m.sicht(z)) : notenLage(z.noten, m.sicht(z)), je: null};
    gemerkt.set(z.noten, neu); return neu;
  }
  const lagenVon = (z, m) => merkeLage(z, m).lagen;
  /** Dasselbe nach Kennung, für die Note, die gerade klingt. */
  function lageVon(z, m) { const l = merkeLage(z, m); return l.je ??= new Map(l.lagen.map(p => [p.note.id, p])); }

  /** Ein Bild der Aufhellung. `lichter`: `{nr, z, note, t0, los, haelt, kraft}`; leer heißt: leeren und Ruhe. */
  function gluehe(lichter, m) {
    if (!cg) return;
    if (glutVoll) cg.clearRect(m.kopf, 0, breitePx - m.kopf, hoehePx);
    glutVoll = lichter.length > 0;
    if (!glutVoll) return;
    const c = cg;
    const da = lichter.flatMap(l => { const p = lageVon(l.z, m).get(l.note.id); return p ? [{...ort(p, l.z.y, m), l, f: farbe(l.z.farbe)}] : []; });
    if (!hell) {
      // Auf dem Glas: genau die Note, kein Saum.
      for (const {l, f, x, oben, b, h} of da) { c.globalAlpha = Math.min(1, l.kraft * l.staerke); c.fillStyle = rgba(mische(f, WEISS, 0.72), 0.92); rund(c, x, oben, b, h, 1.5); c.fill(); }
      c.globalAlpha = 1; return;
    }
    // Auf hellem Grund: Der Ton steht voll in seiner Farbe, um ihn ein weißer Rand, der beim Anschlag weit ausgreift und dann eng
    // anliegt, vorn Bernstein, solange er klingt. Erst alle Ränder, dann die Töne: In einem Akkord deckt keiner den anderen an.
    const kante = rast(2), bernstein = rgba(farbe('display-live'), 1), staerke = l => Math.min(1, l.kraft * 1.8);
    c.strokeStyle = rgba(WEISS, 1);
    for (const {l, x, oben, b, h} of da) {
      const saum = 1.5 + 2 * Math.max(0, 2 * l.kraft - 1);
      c.globalAlpha = staerke(l); c.lineWidth = saum; rund(c, x - saum / 2, oben - saum / 2, b + saum, h + saum, 1.5 + saum / 2); c.stroke();
    }
    for (const {l, f, x, oben, b, h} of da) {
      c.globalAlpha = staerke(l);
      c.fillStyle = rgba(f, 1); rund(c, x, oben, b, h, l.z.melodisch ? 0 : 1.5); c.fill();
      if (b >= 3 * kante) { c.fillStyle = bernstein; c.fillRect(x, oben, kante, h); }
    }
    c.globalAlpha = 1;
  }

  /**
   * Ein Bild der Pegel: je Zeile der gemessene Ausschlag auf der Bahn ihres Faders, mit derselben Teilung und denselben
   * Farben wie im Mixer. `messe(zeile)` gibt ihn linear. Gemalt wird nur, was sich um einen Gerätepixel bewegt.
   */
  function pegelt(zeilen, messe, dt, m) {
    const p = m.pegel, weg = p.b * dichte, gut = Math.round(faderAnteil(-6) * weg), voll = Math.round(faderAnteil(0) * weg);
    let lebt = false;
    zeilen.forEach((z, nr) => {
      let a = ausschlag[nr];
      if (a?.schluessel !== z.schluessel) a = ausschlag[nr] = {schluessel: z.schluessel, wert: 0, lang: a?.lang ?? 0};
      a.wert = pegelFall(a.wert, messe(z), dt);
      if (a.wert < PEGEL_AUS) a.wert = 0; else lebt = true;
      const lang = Math.round(pegelAnteil(a.wert) * weg);
      if (lang === a.lang) return;
      a.lang = lang;
      if (!cg) return;
      const y = z.y + z.h / 2 - 1;
      const stueck = (von, bis, token) => { if (bis > von) { cg.fillStyle = rgba(farbe(token), 1); cg.fillRect(p.x + von / dichte, y, (bis - von) / dichte, 2); } };
      cg.clearRect(p.x - 1, y - 1, p.b + 2, 4);
      stueck(0, Math.min(lang, gut), 'gut'); stueck(gut, Math.min(lang, voll), 'live'); stueck(voll, lang, 'schlecht');
    });
    return lebt;
  }

  /** Ein Bild der Perlen: Auf jeder Linie steht eine da, wo ihr Regler beim Schritt `schritt` ist. Ihre Leinwand hängt am Abspielkopf und
   * wandert mit ihm; hier ändert sich nur die Höhe, gemalt wird erst, wenn eine um einen Gerätepixel weiter ist. */
  function perlt(schritt) {
    if (!cp) return;
    let neu = perlenStand?.length !== faehrt.length;
    perlenStand ??= [];
    for (let i = 0; i < faehrt.length; i++) {
      const z = faehrt[i], hoch = schritt < z.fahrt.bis ? Math.round((z.y + fahrtY(stellungBei(z.fahrt.zug, schritt), z.h)) * dichte) : -99;
      if (perlenStand[i] !== hoch) { perlenStand[i] = hoch; neu = true; }
    }
    if (!neu) return;
    perlenStand.length = faehrt.length;
    cp.clearRect(0, 0, PERLEN_B, hoehePx);
    for (const [r, token] of [[PERLE + PERLE_RING, hell ? 'karte' : 'grund'], [PERLE, 'live']]) {
      cp.fillStyle = rgba(farbe(token), 1);
      for (const hoch of perlenStand) { cp.beginPath(); cp.arc(PERLEN_B / 2, hoch / dichte, r, 0, 2 * Math.PI); cp.fill(); }
    }
  }

  return {groesse, thema, zeichne, gluehe, pegelt, perlt, vergiss() { stand = []; }};
}
