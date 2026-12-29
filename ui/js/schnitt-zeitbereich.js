/**
 * Der Zeitbereich der Schnittfläche — die Rechnung.
 *
 * Eine Auswahl aus Zeit statt aus Clips. Die Clipauswahl meint Kacheln; ein Zeitbereich meint „Takt 3 bis 5, auf
 * allen Spuren“ — auch dort, wo ein Clip nur hineinragt oder gar nichts liegt.
 */

import {
  teilenPlan, clipsKopieren, clipsVerschieben, verschiebenKlage, clipWeg, zeitRipple,
  spurEingefroren, eingefrorenSatz, REGION_MIN_TAKTE,
} from './schnitt-modell.js';

/**
 * Wie kurz ein Zeitbereich sein darf: ein Sechzehntel Takt — dieselbe Zahl wie bei der Region. Beides sind Ansagen
 * über Musik; darunter ist es ein verrutschter Klick und kein Bereich.
 */
export const BEREICH_MIN_TAKTE = REGION_MIN_TAKTE;

/** Fliesskommarauschen an einer Kante ist kein Takt (dieselbe Größenordnung wie `RIPPLE_LUFT` im Modell). */
const LUFT = 1e-9;

const rund = (x) => Math.round(x * 1e6) / 1e6;
const ende = (c) => rund(c.startTakt + c.laengeTakte);

/**
 * Zwei Stellen zu einem Bereich ordnen — oder `null`, wenn er zu kurz ist.
 *
 * @returns {{von: number, bis: number}|null}
 */
export function bereichOrdnen(a, b) {
  const x = Number(a);
  const y = Number(b);
  if (!Number.isFinite(x) || !Number.isFinite(y)) return null;
  const von = rund(Math.max(0, Math.min(x, y)));
  const bis = rund(Math.max(0, Math.max(x, y)));
  return bis - von >= BEREICH_MIN_TAKTE - LUFT ? { von, bis } : null;
}

/** Liegt dieser Clip (oder Abschnitt) ganz im Bereich? */
function ganzDrin(c, von, bis) {
  return c.startTakt >= von - LUFT && ende(c) <= bis + LUFT;
}

/** Ragt er in den Bereich hinein? Kante an Kante ragt nichts. */
function ragtHinein(c, von, bis) {
  return c.startTakt < bis - LUFT && ende(c) > von + LUFT;
}

/** Die Abschnitte, die in den Bereich ragen — die Fläche schreibt sie nicht. */
export function abschnitteImBereich(m, von, bis) {
  return (Array.isArray(m?.gruppen) ? m.gruppen : []).filter((g) => ragtHinein(g, von, bis));
}

/**
 * Was im Bereich liegt, ohne etwas zu ändern — für das Bild und die Zahl an den Knöpfen.
 *
 * @returns {{ganz: number, angeschnitten: number, spuren: number[]}} Clips ganz darin, Clips, die eine Kante
 *   überspannen, und die Spuren, auf denen überhaupt etwas hineinragt.
 */
export function bereichInhalt(m, von, bis) {
  const drin = (Array.isArray(m?.clips) ? m.clips : []).filter((c) => ragtHinein(c, von, bis));
  const ganz = drin.filter((c) => ganzDrin(c, von, bis)).length;
  return {
    ganz,
    angeschnitten: drin.length - ganz,
    spuren: [...new Set(drin.map((c) => c.spur))].sort((a, b) => a - b),
  };
}

/**
 * Teilt an beiden Kanten alles, was sie überspannt — der gemeinsame erste Schritt jeder Tat.
 *
 * Eine Kante, an der nichts liegt, ist kein Hindernis: `teilenPlan` sagt dort „kein Clip“ und nennt kein Ziel;
 * das ist die Auskunft „hier ist nichts zu teilen“, keine Absage. Jede andere Klage (ein Stück unter 12 ms, ein
 * Schnitt in einer gesetzten Blende, eine eingefrorene Spur) sagt die ganze Tat ab und nennt die Kante dazu.
 *
 * @param {object} m Die Fläche.
 * @param {number} von Anfang in Takten.
 * @param {number} bis Ende in Takten.
 * @param {string} idBasis Vorsilbe der Kennungen neuer Stücke.
 * @returns {{modell: object, innen: string[], geteilt: number, klage: null}|{modell: null, klage: string}}
 *   `innen`: die Clips, die danach ganz im Bereich liegen; `geteilt`: wie viele Schnitte dafür nötig waren.
 */
export function bereichSchnitt(m, von, bis, idBasis) {
  const b = bereichOrdnen(von, bis);
  if (!m || !Array.isArray(m.clips)) return { modell: null, klage: 'es gibt keine Fläche' };
  if (!b) return { modell: null, klage: 'der Bereich hat keine Länge' };
  const basis = typeof idBasis === 'string' && idBasis ? idBasis : 'zb';
  let neu = m;
  let geteilt = 0;
  for (const [vorsilbe, stelle, wort] of [['a', b.von, 'Anfang'], ['b', b.bis, 'Ende']]) {
    const plan = teilenPlan(neu, stelle, 'alle', { idBasis: `${basis}${vorsilbe}` });
    if (plan.klage) {
      if (!plan.ziele.length) continue;
      return { modell: null, klage: `am ${wort} des Bereichs lässt sich nicht teilen — ${plan.klage}` };
    }
    neu = plan.modell;
    geteilt += plan.ziele.length;
  }
  const innen = neu.clips.filter((c) => ganzDrin(c, b.von, b.bis)).map((c) => c.id);
  return { modell: neu, innen, geteilt, klage: null };
}

/** Der Satz, wenn ein Clip des Bereichs auf einer eingefrorenen Spur liegt — sonst `null`. */
function gefrorenKlage(m, ids) {
  const wunsch = new Set(ids);
  const c = m.clips.find((x) => wunsch.has(x.id) && spurEingefroren(m, x.spur));
  return c ? eingefrorenSatz(m, c.spur) : null;
}

/**
 * Den Inhalt des Bereichs in eine Ablage — die Fläche bleibt, wie sie ist.
 *
 * Geteilt wird nur im Entwurf: Die Stücke, die im Bereich liegen, gehen in die Ablage, das Modell wird verworfen.
 * Die Ablage zählt ab dem Anfang des Bereichs, nicht ab ihrem ersten Clip — zwei Takte Stille vor dem ersten
 * Ton gehören zum kopierten Bereich.
 *
 * @returns {{ablage: object, anzahl: number, klage: null}|{ablage: null, klage: string}}
 */
export function bereichKopieren(m, von, bis, idBasis) {
  const s = bereichSchnitt(m, von, bis, idBasis);
  if (s.klage) return { ablage: null, klage: s.klage };
  if (!s.innen.length) return { ablage: null, klage: 'im Bereich liegt kein Clip' };
  const b = bereichOrdnen(von, bis);
  const innen = new Set(s.innen);
  const clips = s.modell.clips.filter((c) => innen.has(c.id));
  const ablage = clipsKopieren(s.modell, s.innen);
  if (!ablage) return { ablage: null, klage: 'im Bereich liegt kein Clip' };
  const erster = Math.min(...clips.map((c) => c.startTakt));
  const vorlauf = rund(erster - b.von);
  ablage.clips = ablage.clips.map((c) => ({ ...c, startTakt: rund(c.startTakt + vorlauf) }));
  ablage.bereich = {
    laengeTakte: rund(b.bis - b.von),
    vonSpur: Math.min(...clips.map((c) => c.spur)),
  };
  return { ablage, anzahl: ablage.clips.length, klage: null };
}

/**
 * Den Bereich leeren — mit oder ohne Nachrücken.
 *
 * - ohne Nachrücken: Was im Bereich klingt, ist weg; die Zeit bleibt als Stille stehen, nichts dahinter bewegt
 *   sich. Ein Abschnitt, der hineinragt, bleibt liegen (die Fläche schreibt Abschnitte nicht) und wird gezählt.
 * - mit Nachrücken: Der Bereich selbst verschwindet, alle Spuren rücken um seine Länge nach — auch über
 *   Stille (`zeitRipple`). Ein Abschnitt dahinter oder darin sagt die Tat ab, mit dem Satz des Modells.
 *
 * @param {{nachruecken?: boolean, idBasis?: string}} [wie]
 * @returns {{modell: object, weg: number, geteilt: number, abschnitte: number, klage: null}
 *   |{modell: null, klage: string}}
 */
export function bereichLoeschen(m, von, bis, wie = {}) {
  const s = bereichSchnitt(m, von, bis, wie.idBasis);
  if (s.klage) return { modell: null, klage: s.klage };
  const b = bereichOrdnen(von, bis);
  const gefroren = gefrorenKlage(s.modell, s.innen);
  if (gefroren) return { modell: null, klage: gefroren };
  const abschnitte = abschnitteImBereich(s.modell, b.von, b.bis).length;
  if (wie.nachruecken === true) {
    const r = zeitRipple(s.modell, s.innen, b.von, b.bis);
    if (r.klage) return { modell: null, klage: r.klage };
    const bewegt = r.modell.clips.some((c) => {
      const alt = s.modell.clips.find((x) => x.id === c.id);
      return alt && alt.startTakt !== c.startTakt;
    }) || ['marken', 'regionen', 'markenAussen', 'regionenAussen']
      .some(key => JSON.stringify(r.modell[key]) !== JSON.stringify(s.modell[key]));
    if (!s.innen.length && !bewegt) return { modell: null, klage: 'im Bereich liegt nichts, und dahinter auch nicht' };
    return { modell: r.modell, weg: s.innen.length, geteilt: s.geteilt, abschnitte: 0, klage: null };
  }
  if (!s.innen.length) {
    return {
      modell: null,
      klage: abschnitte
        ? 'im Bereich liegt nur ein Abschnitt — er lässt sich hier nicht löschen (erst auflösen)'
        : 'im Bereich liegt kein Clip',
    };
  }
  let neu = s.modell;
  for (const id of s.innen) neu = clipWeg(neu, id);
  return { modell: neu, weg: s.innen.length, geteilt: s.geteilt, abschnitte, klage: null };
}

/**
 * Den Inhalt des Bereichs an eine andere Stelle tragen — alle Spuren, ein Delta.
 *
 * An beiden Kanten wird geteilt, dann wandern die Stücke als Gruppe (`clipsVerschieben`): Ihre Abstände sind
 * ihr Inhalt, sie rückt nie an eine Kante, und passt ein Stück am Ziel nicht, wandert keines. Was am Ziel schon
 * liegt, wird nicht überschrieben; das Modell entscheidet wie bei jedem Gruppenzug, ob die Lage erlaubt ist.
 *
 * @param {number} nach Wohin der Anfang des Bereichs kommt, in Takten.
 * @returns {{modell: object, bewegt: string[], dTakt: number, ueberblendet: number, klage: null}
 */
export function bereichVerschieben(m, von, bis, nach, idBasis) {
  const b = bereichOrdnen(von, bis);
  if (!b) return { modell: null, klage: 'der Bereich hat keine Länge' };
  const ziel = rund(Number(nach));
  if (!Number.isFinite(ziel) || ziel < 0) return { modell: null, klage: 'das Ziel liegt vor dem Anfang der Fläche' };
  const dTakt = rund(ziel - b.von);
  if (dTakt === 0) return { modell: null, klage: 'der Bereich liegt schon dort' };
  const s = bereichSchnitt(m, b.von, b.bis, idBasis);
  if (s.klage) return { modell: null, klage: s.klage };
  if (!s.innen.length) return { modell: null, klage: 'im Bereich liegt kein Clip — es gibt nichts zu verschieben' };
  const gefroren = gefrorenKlage(s.modell, s.innen);
  if (gefroren) return { modell: null, klage: gefroren };
  const abschnitt = abschnitteImBereich(s.modell, b.von, b.bis)[0];
  if (abschnitt) {
    return { modell: null, klage: `Abschnitt "${abschnitt.name}" liegt im Bereich und wandert nicht mit — erst auflösen` };
  }
  const neu = clipsVerschieben(s.modell, s.innen, dTakt, 0);
  if (!neu) {
    return { modell: null, klage: verschiebenKlage(s.modell, s.innen, dTakt, 0) ?? 'am Ziel ist kein Platz' };
  }
  const bewegt = new Set(s.innen);
  const liegen = neu.clips.filter((c) => !bewegt.has(c.id));
  const ueberblendet = neu.clips
    .filter((c) => bewegt.has(c.id))
    .filter((c) => liegen.some((o) => o.spur === c.spur && ragtHinein(o, c.startTakt, ende(c))))
    .length;
  return { modell: neu, bewegt: s.innen, dTakt, ueberblendet, klage: null };
}
