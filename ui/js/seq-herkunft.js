/** Die Renderfolge steht in der WAV. Clipposition und Projektname sind keine Zeitquelle. */
import { zeitEinheiten } from './schnitt-ebenen-modell.js';

const SUB = 4294967296n;

/**
 * Der Kanal, über den ein Schnittfenster ein offenes Pult bittet, eine Notenquelle
 * zu zeigen. Nachrichten: `wer` → `hier` (je Pult) → `oeffnen` (an genau eines) →
 * `angenommen` oder `abgelehnt`. Jede trägt die Kennung `id` des Auftrags.
 */
export const SEQ_QUELLKANAL = 'hades-notenquelle';
const text = s => typeof s === 'string' && s.length > 0 && s.length <= 512;
const zeit = n => ({tick:Number(n / SUB), subTick:Number(n % SUB)});

export function seqQuellzielPruefen(z) {
  if (z?.v !== 1 || ![z.projekt,z.projektId,z.revision,z.muster].every(text)
      || !(z.adresse === 'global' || /^[a-p]$/.test(z.adresse))
      || !Number.isSafeInteger(z.editRevision) || z.editRevision < 0
      || !Number.isSafeInteger(z.ppq) || z.ppq <= 0
      || !Array.isArray(z.spuren) || z.spuren.length > 128 || !z.spuren.every(text)
      || zeitEinheiten(z.start) < 0n || zeitEinheiten(z.end) <= zeitEinheiten(z.start)) {
    throw Error('Der Notenquellbereich ist unvollständig.');
  }
  return structuredClone(z);
}

export function seqQuellzielAusUrl(url) {
  const raw = new URL(url, 'http://localhost').searchParams.get('seqQuelle');
  if (raw === null) return null;
  if (raw.length > 8192) throw Error('Der Notenquellbereich ist zu groß.');
  return seqQuellzielPruefen(JSON.parse(raw));
}

export function seqQuellzielUrl(z) {
  return `/?${new URLSearchParams({seqQuelle:JSON.stringify(seqQuellzielPruefen(z))})}`;
}

/** Sekunden im gerenderten Material, nie startTakt (Lage auf der Schnittfläche).
 * Nichtlineares Warp braucht seine echte Abbildung; hier folgt eine erklärte Absage. */
export function seqHerkunftBereiche(h, clip, tempo) {
  if (clip?.warp === true || clip?.warpMarker?.length) throw Error('Für diesen Warp-Clip ist der Notenrücksprung noch nicht eindeutig.');
  // Grenzen wie die Engine: bis 256 Glieder, Wiederholungen ab 1 ohne kleine Obergrenze.
  if (h?.v !== 1 || !Array.isArray(h.folge) || !h.folge.length || h.folge.length > 256
      || !Number.isFinite(h.bpm) || h.bpm <= 0 || !Number.isSafeInteger(h.ppq) || h.ppq <= 0
      || !Number.isFinite(tempo) || tempo <= 0 || !Number.isFinite(clip?.laengeTakte) || clip.laengeTakte <= 0
      || !Number.isFinite(clip.quelleStartS ?? 0) || (clip.quelleStartS ?? 0) < 0
      || !Number.isFinite(clip.tonhoeheHalbtoene ?? 0)) throw Error('Die Sequenzerherkunft ist unvollständig.');
  const rate = clip.tonhoeheModus === 'dauer' ? 1 : 2 ** ((clip.tonhoeheHalbtoene ?? 0) / 12);
  const ticksJeS = h.bpm * h.ppq / 60;
  const von = BigInt(Math.round((clip.quelleStartS ?? 0) * ticksJeS * Number(SUB)));
  const bis = BigInt(Math.round(((clip.quelleStartS ?? 0) + clip.laengeTakte * 240 / tempo * rate) * ticksJeS * Number(SUB)));
  const ende = zeitEinheiten(h.laenge);
  if (von >= ende) throw Error('Dieser Clip liegt nur im Ausklang; dort gibt es keinen weiteren Notenbereich.');
  const folge = h.folge.map(g => {
    const laenge = zeitEinheiten(g.laenge);
    if (laenge <= 0n || !Number.isInteger(g.wiederholungen) || g.wiederholungen < 1 || g.wiederholungen > 4294967295) throw Error('Ungültige Renderfolge.');
    return {...g,einheiten:laenge};
  });
  const umlauf = folge.reduce((n,g) => n + g.einheiten * BigInt(g.wiederholungen), 0n);
  // Direkt zum betroffenen Durchlauf: Eine späte Stelle durchläuft keine früheren Takte.
  let pos = von / umlauf * umlauf;
  const bereiche = [], gesehen = new Set();
  let glieder = 0;
  while (pos < bis && pos < ende) {
    for (const g of folge) for (let n=0;n<g.wiederholungen;n++) {
      if (++glieder > 262144) throw Error('Dieser Ausschnitt enthält zu viele Quellwiederholungen; einen kürzeren Clip wählen.');
      const naechste = pos + g.einheiten;
      const links = von > pos ? von : pos, rechts = [bis,ende,naechste].reduce((a,b)=>a<b?a:b);
      if (links < rechts) {
        const z = seqQuellzielPruefen({v:1,projekt:h.projekt,projektId:h.projektId,revision:h.revision,
          editRevision:h.editRevision,adresse:h.adresse,ppq:h.ppq,muster:g.muster,spuren:g.spuren,
          start:zeit(links-pos),end:zeit(rechts-pos)});
        const key = JSON.stringify(z);
        if (!gesehen.has(key)) { gesehen.add(key); bereiche.push(z); }
      }
      pos = naechste;
    }
  }
  return bereiche;
}
