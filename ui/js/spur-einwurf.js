// Eine Datei aus dem Explorer auf einer Spur des Studios.
//
// Jede Zeile des Rasters nimmt sie, der Kopf wie die Schritte daneben: Auf einer Spur ohne Gerät wird sie ihr Sample, Kokytos
// schneidet sie auf seine Tasten, und unter der letzten Spur entsteht eine neue.
import { gibDatei, nimmtDateien } from './datei-einwurf.js';
import { neueId, seqNoteAn, seqNoteAus } from './protocol.js';
import { spurenVon } from './seq-mixer-modell.js';

/** So heißt Kokytos im Projekt. */
const KOKYTOS = 'slicer';
/** So viele Bilder wartet eine Aufnahme auf seine Front; sonst steht sie nach einem bis drei. */
const BILDER = 120;
const GEWECHSELT = 'Das Stück hat gewechselt, bevor die Datei da war';
/** „beim Wählen“ im Reiter „Klänge“ (`seq-klangbrowser.js`): Wer dort Ruhe will, will sie auch hier. */
const HOERT = 'hades-klaenge-hoeren';
/** Auf diesem Ton klingt ein Sample, wie es ist (`BASIS_NOTE` der Engine), und so lange höchstens (ms). */
const GRUNDTON = 36, PROBE_MS = 1500;
/** So viele Werte fasst ein Sample über alle Kanäle (`SEQUENZER_CLIP_PCM_BYTES_MAX`, vier Byte je Wert). */
const SAMPLE_WERTE = 3 * 1024 * 1024;

/**
 * @param {{
 *   raster: HTMLElement,
 *   studio: object,
 *   sampleAuf: (nr: number, datei: { pfad: string, name: string }) => Promise<void>,
 *   neueSpur: () => Promise<number>,
 *   voll: () => boolean,
 *   still: () => boolean,
 *   naechstesBild?: (tat: () => void) => void,
 * }} o `raster` hält die Zeilen des Racks, `studio` ist, was jeder Dockreiter bekommt (`seq-dock.js`); `neueSpur` nennt die
 *   Nummer der neuen Spur, sobald die Engine sie kennt, `voll`, ob keine mehr dazukommt, `still`, ob weder Stück noch Titel läuft
 * @returns {{ wort: (nr: number) => string | { nein: string }, nimm: (nr: number) => (datei: object) => Promise<void> }} dieselbe
 *   Auskunft und derselbe Weg für die Front der Spur
 */
export function ruesteSpurEinwurf({ raster, studio, sampleAuf, neueSpur, voll, still, naechstesBild = (tat) => requestAnimationFrame(tat) }) {
  const projekt = () => studio.schreibweg?.projekt?.() ?? null, spuren = () => spurenVon(projekt(), studio.adresse());

  function wort(nr) {
    const g = studio.geraetDerSpur(nr);
    if (g) return g.art === KOKYTOS ? `Aufnahme für ${g.name}` : { nein: `${g.name} nimmt keine Datei` };
    return spuren()[nr]?.content.instrument?.sampleSourceId ? 'Sample tauschen' : `Sample auf ${studio.name(nr)}`;
  }
  /** Legt das Sample auf und lässt es einmal hören, wie einen Klang beim Wählen. Neben einem laufenden Stück spräche es in den Takt. */
  async function legeAuf(nr, datei) {
    await sampleAuf(nr, datei);
    let hoert = true;
    try { hoert = globalThis.localStorage?.getItem(HOERT) !== 'aus'; } catch { /* gesperrte Ablage: Vorgabe */ }
    if (!hoert || !still()) return;
    const deck = studio.adresse(), seqDeck = !deck || deck === 'global' ? null : deck;
    studio.sende({ ...seqNoteAn(neueId(), nr, GRUNDTON, 110), seqDeck });
    setTimeout(() => studio.sende({ ...seqNoteAus(neueId(), nr), seqDeck }), PROBE_MS);
  }
  function nimm(nr) {
    const spur = () => `${projekt()?.id}|${spuren()[nr]?.id}`, diese = spur(), g = studio.geraetDerSpur(nr);
    return async (datei) => {
      if (spur() !== diese) throw Error(GEWECHSELT);
      studio.waehle(nr);
      if (!g) { await legeAuf(nr, datei); return; }
      // Geschnitten wird in der Front von Kokytos: Dort sieht man es, und dort steht, was danach zu tun ist.
      studio.waehleReiter('geraet');
      for (let i = 0; i < BILDER; i += 1) {
        if (gibDatei(studio.karte.querySelector(`[data-geraet-fenster="${CSS.escape(g.t.geraet.id)}"] .gf-kokytos`), datei)) return;
        await new Promise(naechstesBild);
      }
      throw Error(`${g.name} ging nicht auf`);
    };
  }

  /** Passt die Datei auf eine Spur? Sonst ein Fehler mit demselben Satz wie die Engine (`zu_lang` in `ws/slices.rs`). */
  async function pruefeLaenge({ pfad }) {
    const r = await studio.holen(`/wellenform-datei?kopf=true&pfad=${encodeURIComponent(pfad)}`).catch(() => null);
    // 423: Ein anderes Programm schreibt sie gerade, und das sagt die Engine.
    if (!r?.ok) throw Error(r?.status === 423 ? await r.text() : 'Diese Datei ist nicht zu lesen.');
    const { frames, kanaele, abtastrate } = await r.json(), hoechstens = Math.floor(SAMPLE_WERTE / Math.max(1, kanaele));
    if (frames > hoechstens) throw Error(`Zu lang für eine Spur, höchstens ${Math.floor(hoechstens / abtastrate)} Sekunden. Kokytos nimmt sie.`);
  }
  /** Der Weg einer Datei unter die letzte Spur. */
  function aufNeue() {
    const stueck = () => `${projekt()?.id}|${studio.adresse()}`, dieses = stueck(), bleibt = () => { if (stueck() !== dieses) throw Error(GEWECHSELT); };
    return async (datei) => {
      // Zuerst die Länge: Sonst bliebe von einem ganzen Titel eine leere Spur im Stück.
      await pruefeLaenge(datei);
      bleibt();
      const nr = await neueSpur();
      bleibt();
      // Die Spur ist da, auch wenn es doch nicht klappt: Dann kommt sie ohne ins Stück.
      try { await legeAuf(nr, datei); } catch (fehler) { studio.klangGeaendert(); throw fehler; }
      studio.waehleReiter('geraet');
    };
  }

  const sicht = () => raster.querySelector('.seq-step-viewport'), fuss = () => raster.querySelector('.seq-step-fuss');
  /** Die Nummer der Spur einer Zeile (ab 0); −1 beim Kopf einer Gruppe. */
  const nummer = (zeile) => spuren().findIndex((s) => s.id === zeile.dataset.spur);
  nimmtDateien(raster, {
    /** Die Zeile auf der Höhe der Hand: Neben ihrem Kopf malt eine Leinwand die Schritte, die von Zeilen nichts weiß. */
    stelle(e) {
      if (!sicht()?.contains(e.target) || e.target.closest('.seq-step-lineal')) return null;
      const ende = fuss();
      if (ende && !ende.hidden && e.clientY >= ende.getBoundingClientRect().top) return ende;
      return [...raster.querySelectorAll('.seq-step-zeile')].find((z) => { const r = z.getBoundingClientRect(); return e.clientY >= r.top && e.clientY < r.bottom; }) ?? null;
    },
    rahmen(zeile) {
      const v = sicht().getBoundingClientRect(), z = zeile.getBoundingClientRect(), top = Math.max(v.top, z.top);
      return { left: v.left, top, width: sicht().clientWidth, height: Math.min(v.top + sicht().clientHeight, z.bottom) - top };
    },
    wort(zeile) {
      if (zeile === fuss()) return voll() ? { nein: 'Alle Spuren sind belegt' } : 'Neue Spur mit dieser Datei';
      const nr = nummer(zeile);
      return nr < 0 ? { nein: `${zeile.querySelector('.seq-gruppe-titel')?.textContent ?? 'Dieses Gerät'} nimmt keine Datei` } : wort(nr);
    },
    nimm: (zeile) => (zeile === fuss() ? aufNeue() : nimm(nummer(zeile))),
  });
  return { wort, nimm };
}
