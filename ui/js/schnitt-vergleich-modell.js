import { clipDehnung } from './schnitt-modell.js';
import { warpBildStuecke, warpQuelleBei } from './schnitt-warp-modell.js';

export const VERGLEICH_CLIPS_MAX = 4;
export const VERGLEICH_SPALTEN_MAX = 2048;

export function fensterTakte({ scrollLeft, breite, taktBreite }) {
  const x = Number(scrollLeft), w = Number(breite), tb = Number(taktBreite);
  if (![x, w, tb].every(Number.isFinite) || w <= 0 || tb <= 0) return null;
  return {
    von: Math.max(0, x / tb), bis: Math.max(0, (x + w) / tb),
    breite: Math.min(VERGLEICH_SPALTEN_MAX, Math.max(1, Math.ceil(w))),
    sichtBreite: Math.max(1, Math.ceil(w)),
  };
}

export function auswahlPruefen(clips) {
  if (!Array.isArray(clips) || clips.length < 2) return { ok: false, grund: 'Mindestens zwei Clips auswaehlen.' };
  if (clips.length > VERGLEICH_CLIPS_MAX) return { ok: false, grund: 'Der Vergleich zeigt hoechstens vier Clips. Bitte die Auswahl verkleinern.' };
  return { ok: true, clips };
}

export function vergleichPlan({ clips, tempo, scrollLeft, breite, taktBreite }) {
  const auswahl = auswahlPruefen(clips);
  if (!auswahl.ok) return auswahl;
  const fenster = fensterTakte({ scrollLeft, breite, taktBreite });
  if (!fenster || !(fenster.bis > fenster.von)) return { ok: false, grund: 'Das sichtbare Zeitfenster ist noch nicht bereit.' };

  const zeilen = clips.map((clip, reihenfolge) => {
    const start = Number(clip.startTakt), laenge = Number(clip.laengeTakte);
    if (!clip?.id || !clip?.pfad || !Number.isFinite(start) || !Number.isFinite(laenge) || laenge <= 0) {
      return { clip, reihenfolge, fehler: 'Dieser Clip hat keine lesbare Quelle oder Zeitlage.' };
    }
    const lokalVon = Math.max(0, fenster.von - start);
    const lokalBis = Math.min(laenge, fenster.bis - start);
    if (!(lokalBis > lokalVon)) return { clip, reihenfolge, ausserhalb: true };
    try {
      const dehnung = clipDehnung(clip, tempo);
      const quelleVonS = warpQuelleBei(clip, lokalVon, tempo, dehnung);
      const quelleBisS = warpQuelleBei(clip, lokalBis, tempo, dehnung);
      if (!Number.isFinite(quelleVonS) || !Number.isFinite(quelleBisS) || quelleBisS <= quelleVonS) {
        return { clip, reihenfolge, fehler: 'Die Quellzeit dieses Clips ist nicht abbildbar.' };
      }
      let stuecke = warpBildStuecke(clip, tempo, dehnung, lokalVon, lokalBis, fenster.breite);
      if (!stuecke.length) stuecke = [{ quelleX: 0, quelleBreite: fenster.breite, zielX: 0, zielBreite: fenster.breite }];
      const x = (start + lokalVon - fenster.von) / (fenster.bis - fenster.von) * fenster.breite;
      const endeX = (start + lokalBis - fenster.von) / (fenster.bis - fenster.von) * fenster.breite;
      return {
        clip, reihenfolge, lokalVon, lokalBis, quelleVonS, quelleBisS, dehnung,
        zielX: x, zielBreite: Math.max(1, endeX - x), fensterBreite: fenster.breite,
        stuecke, spalten: Math.min(VERGLEICH_SPALTEN_MAX, Math.max(128, 2 ** Math.ceil(Math.log2(Math.max(128, fenster.breite))))),
      };
    } catch {
      return { clip, reihenfolge, fehler: 'Die Zeitabbildung dieses Clips ist ungueltig.' };
    }
  }).sort((a, b) => Number(a.clip?.startTakt) - Number(b.clip?.startTakt) || a.reihenfolge - b.reihenfolge);

  return { ok: true, fenster, zeilen };
}

export function vergleichSchluessel({ projekt, modus, plan }) {
  if (!plan?.ok) return JSON.stringify([projekt ?? null, modus, plan?.grund ?? 'ungueltig']);
  return JSON.stringify([
    projekt ?? null, modus, plan.fenster,
    plan.zeilen.map(({ clip, fehler, ausserhalb, quelleVonS, quelleBisS, dehnung, stuecke }) => [
      clip?.id, clip?.pfad, clip?.quellenSchluessel ?? null, clip?.startTakt, clip?.laengeTakte,
      clip?.quelleStartS, clip?.warp, clip?.warpKontext, fehler ?? null, Boolean(ausserhalb),
      quelleVonS ?? null, quelleBisS ?? null, dehnung ?? null,
      (stuecke ?? []).map(({ quelleX, quelleBreite, zielX, zielBreite }) => [quelleX, quelleBreite, zielX, zielBreite]),
    ]),
  ]);
}

export function vergleichXBeiTakt(takt, fenster, breite) {
  if (!Number.isFinite(takt) || !fenster || !(fenster.bis > fenster.von) || !(breite > 0)) return null;
  return (takt - fenster.von) / (fenster.bis - fenster.von) * breite;
}

export function vergleichZielStueck(zeile, stueck, breite = zeile?.fensterBreite) {
  if (!zeile || !stueck || !(zeile.fensterBreite > 0) || !(breite > 0)) return null;
  const faktor = zeile.zielBreite / zeile.fensterBreite;
  return {
    x: (zeile.zielX + stueck.zielX * faktor) * (breite / zeile.fensterBreite),
    breite: stueck.zielBreite * faktor * (breite / zeile.fensterBreite),
  };
}

export function vergleichAntwortAktuell(auftrag, aktuell) {
  return Boolean(auftrag && aktuell && !auftrag.controller?.signal?.aborted
    && auftrag.generation === aktuell.generation && auftrag.schluessel === aktuell.schluessel);
}
