// Ein Sample auf eine Spur legen oder von ihr nehmen.
//
// `seqClip` wirkt nur in der Engine.
import { neueId, seqClip } from './protocol.js';

/**
 * @param {{ sende: (befehl: object, erfolgstext: string) => boolean, sichern: () => void }} w `sichern` übernimmt den Klang
 *   der Engine ins Stück
 */
export function ruesteSampleAuflegen({ sende, sichern }) {
  const unterwegs = new Map();
  return {
    /** Schickt den Befehl und nennt seine Nummer, oder `null`, wenn er nicht hinausging. Ohne `pfad` nimmt er ab. `danach` hört
     * die Absage der Engine, oder `null`, sobald das Sample liegt. */
    lege(stimme, pfad, erfolgstext, danach = () => {}) {
      const befehl = seqClip(neueId(), stimme, pfad);
      if (!sende(befehl, erfolgstext)) return null;
      unterwegs.set(befehl.id, danach);
      return befehl.id;
    },
    /** Die Antwort der Engine auf irgendeinen Befehl; `absage` ist ihr Satz, wenn sie ihn nicht ausführt. */
    antwort(id, absage = null) {
      const danach = unterwegs.get(id);
      if (!danach) return;
      unterwegs.delete(id);
      if (absage === null) sichern();
      danach(absage);
    },
  };
}
