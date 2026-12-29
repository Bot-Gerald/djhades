// Würfeln für die Geräte: eine Linie in der Tonart, Schläge für Trommelspuren, Wiederholen nach n Schritten. Rein und
// mit fester Saat: dieselbe Saat gibt dieselbe Linie.
import { neueNote, tickVon } from './geraet-noten.js';
import { TAKT, verteilt, wuerfel } from './noten-rechnen.js';
import { stufeVon, tonVonStufe } from './tonart.js';

export const WUERFEL_VORGABE = Object.freeze({ dichte: 0.7, akzente: 0.25, gleiten: 0.2, oktaven: 0.15 });
/** Die Wiederholungen, die eine Linie gegen den Takt wandern lassen. */
export const WIEDERHOLUNGEN = Object.freeze([3, 5, 7, 12, 15]);
const NORMAL = 96, AKZENT = 127;
/** Terz, Quinte und Septime klingen in Moll, Phrygisch und Dorisch gleich: Diese Leitern hört man erst an der Stufe, die sie anders haben. */
const KENNSTUFE = Object.freeze({ phrygisch: 1, phrygischdominant: 1, dorisch: 5 });
const schrittVon = (n, raster) => Math.round(tickVon(n.start) / raster);

/** Ein Takt der vorhandenen Linie als Schritte `{ an, stufe, akzent, gleitet, ton }`, damit ein Schloss etwas zu halten hat. */
export function linieLesen(noten, { laenge = TAKT, raster = 240 } = {}) {
  const n = Math.max(1, Math.round(Math.min(laenge, TAKT) / raster)), reihe = Array.from({ length: n }, () => null);
  for (const x of [...(noten ?? [])].sort((a, b) => tickVon(a.start) - tickVon(b.start))) {
    const i = schrittVon(x, raster);
    if (i >= 0 && i < n && !reihe[i]) reihe[i] = { ton: x.pitch, akzent: x.velocity >= 120, ende: tickVon(x.start) + tickVon(x.duration) };
  }
  return reihe.map((s, i) => {
    if (!s) return null;
    let j = i + 1;
    while (j < n && !reihe[j]) j += 1;
    return { ton: s.ton, akzent: s.akzent, gleitet: s.ende > j * raster + 1 };
  });
}

/**
 * Würfelt eine einstimmige Linie über das ganze Muster.
 * @param {{ noten?: object[], spur: string, laenge: number, tonart: { grundton: number, leiter: string }, saat: number,
 *   kennung: () => string, lage?: number, raster?: number, modus?: string, dichte?: number, akzente?: number, gleiten?: number,
 *   oktaven?: number, sperren?: { rhythmus?: boolean, toene?: boolean, betonung?: boolean } }} w
 *   `noten`: die Noten dieser Spur im Muster (werden ersetzt), `lage`: ungefähre Tonhöhe des Grundtons (Vorgabe aus den Noten,
 *   sonst 36), `sperren`: was vom ersten Takt der vorhandenen Linie stehen bleibt.
 */
export function wuerfleLinie(w) {
  const { dichte, akzente, gleiten, oktaven } = { ...WUERFEL_VORGABE, ...w };
  const raster = w.raster ?? 240, schritte = Math.max(1, Math.round(Math.min(w.laenge, TAKT) / raster)), alt = linieLesen(w.noten, w);
  const etwas = alt.some(Boolean), sperren = etwas ? w.sperren ?? {} : {};
  if (sperren.rhythmus && sperren.toene && sperren.betonung) return { gesperrt: 'Alle drei Schlösser sind zu' };
  const tief = etwas ? Math.min(...alt.filter(Boolean).map((s) => s.ton)) : w.lage ?? 36, ziel = w.lage ?? tief;
  let grund = w.tonart.grundton + 12 * Math.round((ziel - w.tonart.grundton) / 12);
  while (grund < 12) grund += 12;
  // Drei eigene Würfel: Ein Schloss ändert die beiden anderen nicht.
  const zR = wuerfel(w.saat * 3 + 1), zT = wuerfel(w.saat * 3 + 2), zB = wuerfel(w.saat * 3 + 3);
  // Eine Säurelinie bleibt am Grundton und bricht nur aus: sechs von zehn Zügen sind er selbst.
  const nullstufe = stufeVon(w.tonart, grund).stufe, topf = [0, 0, 0, 0, 0, 0, 2, 4, KENNSTUFE[w.tonart.leiter] ?? 4, 6];
  const zieheTon = () => {
    const stufe = topf[Math.floor(zT() * topf.length)], sprung = zT() < oktaven ? 12 : 0;
    return Math.min(127, tonVonStufe(w.tonart, nullstufe + stufe) + sprung);
  };
  // Eine schwere Stelle wird öfter getroffen als eine leichte; die mittlere Dichte bleibt.
  const an = Array.from({ length: schritte }, (_, i) => { const z = zR(); return i === 0 || z < dichte + (i % 4 === 0 ? 0.12 : i % 2 ? -0.06 : 0); });
  const tonReihe = Array.from({ length: schritte }, (_, i) => { const t = zieheTon(); return i === 0 ? grund : t; });
  const betont = Array.from({ length: schritte }, () => zB() < akzente), gebunden = Array.from({ length: schritte }, () => zB() < gleiten);
  const alteToene = alt.filter(Boolean).map((s) => s.ton);
  let gezaehlt = 0;
  const takt = an.map((neu, i) => {
    if (!(sperren.rhythmus ? alt[i] : neu)) return null;
    const ton = sperren.toene ? alt[i]?.ton ?? alteToene[gezaehlt % alteToene.length] : tonReihe[i];
    gezaehlt += 1;
    return { ton, akzent: sperren.betonung ? !!alt[i]?.akzent : betont[i], gleitet: sperren.betonung ? !!alt[i]?.gleitet : gebunden[i] };
  });
  const takte = Math.ceil(w.laenge / TAKT), alle = [];
  for (let t = 0; t < takte; t++) {
    const reihe = takt.map((s) => (s ? { ...s } : null));
    if (t === takte - 1 && takte > 1 && !sperren.toene) {
      // Der letzte Takt antwortet: eine Note der zweiten Hälfte bekommt einen anderen Ton.
      const wahl = reihe.map((s, i) => (s && i >= schritte / 2 ? i : -1)).filter((i) => i >= 0);
      if (wahl.length) {
        const i = wahl[Math.floor(zT() * wahl.length)], vorher = reihe[i].ton;
        for (let n = 0; n < 8 && reihe[i].ton === vorher; n++) reihe[i].ton = zieheTon();
      }
    }
    reihe.forEach((s, i) => { if (s) alle.push({ ...s, i: t * schritte + i }); });
  }
  const setzen = alle.map((s, k) => {
    const start = s.i * raster, folgt = alle[k + 1] ? alle[k + 1].i * raster : w.laenge, anschluss = folgt - start <= 2 * raster && alle[k + 1];
    const dauer = s.gleitet && anschluss ? folgt - start + raster / 4 : raster * 0.55;
    return neueNote({ id: w.kennung(), trackId: w.spur, startTick: start, dauerTicks: Math.round(Math.min(dauer, w.laenge - start)),
      pitch: s.ton, velocity: s.akzent ? AKZENT : NORMAL, mode: w.modus ?? 'gate' });
  });
  return { weg: (w.noten ?? []).map((n) => n.id), setzen };
}

/** Wie viele Schläge je Takt eine Rolle bekommt und wo sie anfängt. */
export const TROMMELROLLEN = Object.freeze({
  kick: { schlaege: [4, 4], dreh: [0], staerke: 112 },
  clap: { schlaege: [2, 2], dreh: [4], staerke: 108 },
  snare: { schlaege: [2, 3], dreh: [4], staerke: 104 },
  hut: { schlaege: [6, 13], dreh: [0, 1, 2], staerke: 84 },
  offen: { schlaege: [4, 4], dreh: [2], staerke: 96 },
  becken: { schlaege: [3, 8], dreh: [0, 2], staerke: 84 },
  tom: { schlaege: [2, 5], dreh: [1, 3, 6, 7, 11], staerke: 92 },
  klang: { schlaege: [3, 7], dreh: [0, 1, 2, 3, 5], staerke: 88 },
});

/** Ein Takt gleichmäßig verteilter Schläge als Anschlagreihe, um `dreh` Schritte nach hinten gerückt. */
export function schlagReihe(schlaege, schritte, dreh, staerke, z) {
  const v = verteilt(schlaege, schritte);
  return v.map((_, i) => (v[(i - dreh + schritte * 2) % schritte] ? Math.max(1, Math.min(127, Math.round(staerke * (i % 4 === 0 ? 1.08 : i % 2 ? 0.78 : 0.95) + (z() - 0.5) * 12))) : 0));
}

/**
 * Würfelt Schläge für die gewählten Trommelspuren (jede bekommt eine eigene Verteilung).
 * @param {{ spuren: { spur: string, rolle?: string, ton?: number, modus?: string }[], noten?: object[], laenge: number, saat: number,
 *   kennung: () => string, raster?: number }} w  `noten`: die Noten dieser Spuren im Muster (werden ersetzt).
 */
export function wuerfleTrommeln(w) {
  if (!w.spuren?.length) return { gesperrt: 'Es ist keine Trommelspur gewählt' };
  const raster = w.raster ?? 240, schritte = Math.round(TAKT / raster), ids = new Set(w.spuren.map((s) => s.spur)), setzen = [];
  w.spuren.forEach((s, k) => {
    const r = TROMMELROLLEN[s.rolle] ?? TROMMELROLLEN.klang, z = wuerfel(w.saat * 31 + k * 7 + 1);
    const schlaege = r.schlaege[0] + Math.floor(z() * (r.schlaege[1] - r.schlaege[0] + 1)), dreh = r.dreh[Math.floor(z() * r.dreh.length)];
    // Zwei Schläge heißen Zwei und Vier: Abstand acht Schritte ab dem Versatz.
    const reihe = schlagReihe(schlaege, schritte, dreh, r.staerke, z);
    for (let i = 0; i * raster < w.laenge; i++) if (reihe[i % schritte]) {
      setzen.push(neueNote({ id: w.kennung(), trackId: s.spur, startTick: i * raster, dauerTicks: Math.min(raster / 2, w.laenge - i * raster),
        pitch: s.ton ?? 60, velocity: reihe[i % schritte], mode: s.modus ?? 'oneShot' }));
    }
  });
  return { weg: (w.noten ?? []).filter((n) => ids.has(n.trackId)).map((n) => n.id), setzen };
}

export function wiederholeNach({ noten, laenge, schritte, raster = 240, kennung }) {
  const ab = schritte * raster, kopf = (noten ?? []).filter((n) => tickVon(n.start) < ab - 1);
  if (!kopf.length) return { gesperrt: `In den ersten ${schritte} Schritten steht keine Note` };
  if (ab >= laenge) return { gesperrt: 'Das Muster ist dafür zu kurz' };
  const setzen = [];
  for (let t = ab; t < laenge; t += ab) for (const n of kopf) {
    const start = tickVon(n.start) + t;
    if (start < laenge) setzen.push({ ...n, id: kennung(), start: { tick: start, subTick: n.start?.subTick ?? 0 }, originalStart: null,
      duration: { tick: Math.max(1, Math.min(tickVon(n.duration), laenge - start)), subTick: 0 } });
  }
  return { weg: noten.filter((n) => tickVon(n.start) >= ab - 1).map((n) => n.id), setzen };
}
