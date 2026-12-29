/** Derselbe exakte Tickbereich wie MusicalTime::valid, begrenzt auf die Länge
 * der Schnittfläche. Ansicht und Renderdurchläufe verändern diese Quelllänge nicht. */
import { zeitEinheiten } from './schnitt-ebenen-modell.js';

/** So viele Takte darf ein Muster haben. */
export const SEQ_TAKTE_MAX = 4096;

export function seqLaengePruefen(laenge) {
  if (zeitEinheiten(laenge) <= 0n) throw Error('Eine positive, exakt darstellbare Musterlänge wählen.');
  return laenge;
}

export function seqTakteHoechstens(ppq) {
  if (!Number.isSafeInteger(ppq) || ppq <= 0) throw Error('Der Projektzeitmaßstab fehlt.');
  return Math.min(SEQ_TAKTE_MAX, Number(BigInt(Number.MAX_SAFE_INTEGER) / (BigInt(ppq) * 4n)));
}

export function seqLaengeAusTakten(takte, ppq) {
  if (!Number.isSafeInteger(takte) || takte < 1 || takte > seqTakteHoechstens(ppq)) {
    throw Error(`1 bis ${seqTakteHoechstens(ppq)} ganze Takte wählen – so viele wie die Schnittfläche.`);
  }
  return seqLaengePruefen({tick:Number(BigInt(takte) * BigInt(ppq) * 4n), subTick:0});
}
