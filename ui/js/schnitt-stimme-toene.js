// „Aglaope“: die gesungenen Töne im Stimmfenster, was die Hand mit ihnen macht und wo sie klingen. Rechnet ohne Browser.
import { harmonieton, leiterton } from './singleiter.js';
import { SKALEN, leiterVon, tonName } from './schnitt-stimme-regler.js';

/** Mehr gezogene Töne nimmt die Engine nicht (`ZUEGE_MAX` in `analyze/stimme/zug.rs`). */
export const ZUEGE_MAX = 512;
/** Weiter trägt sie einen Ton nicht, in Halbtönen (`HALBTOENE_MAX`). */
export const ZUG_WEIT = 24;
/** Liegt der nächste Ton so nah, singt die Stimme durch, und der Tonfang hält ein wenig am vorigen fest. */
const NAH_S = 0.015;
/** So weit neben einem Balken greift die Hand ihn noch, in Pixeln. */
const GREIF_X = 4, GREIF_Y = 6;

const deckung = (a, b) => Math.min(a.bisS, b.bisS) - Math.max(a.vonS, b.vonS);
/** Meint dieser Zug diesen Ton? Beide in derselben Zeit gezählt. */
const meint = (z, t) => deckung(z, t) > 0.5 * Math.min(z.bisS - z.vonS, t.bisS - t.vonS);
const rund = (s) => Math.round(s * 1e4) / 1e4;

/**
 * Jeder gesungene Ton an seinem Platz: `{ vonS, bisS, ton, ohne, ziel, basis, gezogen }`. `abS` ist die Quellsekunde des
 * Clipanfangs.
 */
export function tonPlaetze(toene, wahl, tonart, abS) {
  const { tonfang, tonhoehe, art, artAnteil, zuege = [] } = wahl, stufen = leiterVon(tonart?.skala), grund = tonart?.grundton ?? 0;
  // Ohne Tonfang bleibt der Gesang frei; Vocoder und Flüstern holen den Ton immer zur Leiter.
  const rastet = tonfang > 0.001 || (['vocoder', 'fluestern'].includes(art) && artAnteil > 0.5);
  let alt = 0, ende = -1, j = 0;
  return toene.map((t) => {
    const hier = { vonS: t.vonS + abS, bisS: t.bisS + abS };
    alt = leiterton(stufen, grund, t.ton, t.vonS - ende < NAH_S ? alt : 0);
    ende = t.bisS;
    while (j < zuege.length && zuege[j].bisS <= hier.vonS) j += 1;
    let zug = null;
    for (let k = j; !zug && k < zuege.length && zuege[k].vonS < hier.bisS; k += 1) if (meint(zuege[k], hier)) zug = zuege[k];
    const ohne = (rastet ? alt : t.ton) + tonhoehe;
    return { ...t, ohne, ziel: zug ? t.ton + zug.toene + tonhoehe : ohne, basis: zug ? t.ton + zug.toene : alt, gezogen: !!zug };
  });
}

/** Wo eine Harmonie über oder unter diesem Ton singt: immer auf der Leiter. */
export const harmonieAuf = (platz, stufen, wahl, tonart) => harmonieton(Math.max(0, SKALEN.findIndex((s) => s[0] === tonart?.skala)), tonart?.grundton ?? 0, platz.basis, stufen) + wahl.tonhoehe;

/** Ob jemand die Melodie singt: Automat und Akkordstimme allein haben ihre eigenen Töne, ein Flüstern hat keine. */
export const singtMelodie = (wahl) => wahl.art === 'gesang' || wahl.artAnteil < 0.999 || (wahl.art === 'vocoder' && wahl.traeger === 'melodie') || wahl.harmonien.some((h) => h.stufen);

/** Die Züge, nachdem die Hand diesen Ton gesetzt hat. Rückgängig behält die alten. */
export function mitZug(zuege, t, abS, halbtoene = null) {
  const neu = { vonS: rund(t.vonS + abS), bisS: rund(t.bisS + abS), toene: Math.round((halbtoene ?? 0) * 100) / 100 };
  const rest = (zuege ?? []).filter((z) => !meint(z, neu));
  return halbtoene === null ? rest : [...rest, neu].sort((a, b) => a.vonS - b.vonS);
}

/** Die Züge, die zwischen zwei Quellsekunden etwas bewegen. */
export const zuegeIn = (zuege, vonS, bisS) => (zuege ?? []).filter((z) => z.bisS > vonS && z.vonS < bisS);
/** Dieselben Züge, gezählt ab einer Quellsekunde (`weg` positiv: für die Engine) und zurück (negativ). */
export const zuegeAb = (zuege, weg) => (zuege ?? []).map((z) => ({ ...z, vonS: rund(z.vonS - weg), bisS: rund(z.bisS - weg) }));
/** Der früheste Zug, den nur eine der beiden Listen kennt: Dort hört man, was sich geändert hat. */
export function andererZug(a, b) {
  const text = (l) => new Set((l ?? []).map((z) => JSON.stringify(z))), [x, y] = [text(a), text(b)];
  return [...(a ?? []).filter((z) => !y.has(JSON.stringify(z))), ...(b ?? []).filter((z) => !x.has(JSON.stringify(z)))].sort((p, q) => p.vonS - q.vonS)[0] ?? null;
}

/** Wohin der gezogene Ton rastet: auf die gewählte Leiter; frei bleibt er auf den Cent dort, wo die Hand ist. */
export const rasteTon = (roh, frei, tonart) => (frei || !tonart ? Math.round(roh * 100) / 100 : leiterton(leiterVon(tonart.skala), tonart.grundton, roh));

/** „C4“, neben der Taste „C4 +30 ct“. */
export function sagTon(ton, tonart) {
  const cent = Math.round((ton - Math.round(ton)) * 100);
  return `${tonName(ton, tonart?.grundton ?? null, tonart?.skala)}${cent ? ` ${cent > 0 ? '+' : '−'}${Math.abs(cent)} ct` : ''}`;
}

/** Der Ton unter dem Zeiger, seine Nummer oder −1. Auch knapp daneben greift die Hand; von zweien gilt der nähere. */
export function silbeBei(lage, plaetze, x, y) {
  if (x < lage.x0 - GREIF_X || y > lage.unten) return -1;
  let best = 1, nr = -1;
  plaetze.forEach((t, i) => {
    const seite = Math.max(lage.x(t.vonS) - x, x - lage.x(t.bisS), 0), hoch = Math.max(0, Math.abs(lage.y(t.ziel) - y) - lage.halb);
    const d = Math.hypot(seite / GREIF_X, hoch / GREIF_Y);
    if (d < best) { best = d; nr = i; }
  });
  return nr;
}
