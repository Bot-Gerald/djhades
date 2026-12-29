// Pegelanzeige: lineare Werte von der Engine, Dezibel für das Auge.
//
// Die Engine schickt bewusst lineare Werte und rechnet kein log10 im Hotpath.

/** Unteres Ende der Skala. Darunter ist für einen Mixer nichts mehr zu sehen. */
export const DB_MIN = -60;

/**
 * Oberes Ende. Über 0 dB wird geklemmt, aber die gehaltene Spitze wird vor
 * der Klemmung gemessen — die Kopffreiheit zeigt also echte Übersteuerung an.
 */
export const DB_MAX = 6;

/**
 * Linearer Pegel zu Dezibel.
 * @param {number} linear
 * @returns {number} dB, oder -Infinity bei Stille
 */
export function linearZuDb(linear) {
  if (!Number.isFinite(linear) || linear <= 0) return -Infinity;
  return 20 * Math.log10(linear);
}

/**
 * Dezibel zu einem Anteil 0…1 auf der Skala.
 * @param {number} db
 * @returns {number}
 */
export function dbZuAnteil(db) {
  if (!Number.isFinite(db)) return db > 0 ? 1 : 0;
  return Math.min(1, Math.max(0, (db - DB_MIN) / (DB_MAX - DB_MIN)));
}

/**
 * Linearer Pegel direkt zum Anteil auf der Skala.
 * @param {number} linear
 * @returns {number}
 */
export function linearZuAnteil(linear) {
  return dbZuAnteil(linearZuDb(linear));
}

/** Ab hier warnt jeder Pegel, über 0 dB ist es zu viel; dieselben Schwellen tragen die Verläufe der Stilblätter. */
export const DB_WARNUNG = -6;

/** Die Zone eines Pegels in Dezibel: `gut` (grün), `warn` (Bernstein), `rot`. */
export const zoneVon = (db) => (db > 0 ? 'rot' : db >= DB_WARNUNG ? 'warn' : 'gut');

/**
 * Dezibel für die Anzeige. Stille wird als −∞ geschrieben, nicht als −60.
 * @param {number} db
 * @returns {string}
 */
export function dbText(db) {
  if (!Number.isFinite(db) && db !== -Infinity) return '— dB';
  // Unterhalb des Skalenendes ist die Zahl bedeutungslos. Die Skala endet bei
  // DB_MIN, also endet auch die Anzeige dort.
  if (db <= DB_MIN) return '−∞ dB';
  return `${db.toFixed(1).replace('.', ',').replace('-', '−')} dB`;
}

/**
 * Wo 0 dB auf der Skala sitzt, als CSS-Prozentwert.
 * Wird von index.css für den Strich gebraucht.
 */
export const NULL_DB_PROZENT = `${dbZuAnteil(0) * 100}%`;

/**
 * Eine Pegelanzeige: breiter Balken für den Effektivwert, schmaler Strich für
 * die Spitze, dazu die Übersteuerungslampe.
 *
 * Hält keinen eigenen Zustand ausser den Elementen — gezeichnet wird immer aus dem
 * zuletzt gemeldeten Wert, wie überall in der Oberfläche.
 */
export class Pegelanzeige {
  /**
   * @param {{rms: HTMLElement|null, spitze: HTMLElement|null,
   *          zahl: HTMLElement|null, clip: HTMLElement|null}} teile
   */
  constructor(teile) {
    this.rms = teile.rms;
    this.spitze = teile.spitze;
    this.zahl = teile.zahl;
    this.clip = teile.clip;
  }

  /**
   * Übernimmt einen Pegel, wie ihn das Protokoll liefert.
   * @param {{spitze: number, rms: number, gehalten: number}|null} pegel
   */
  aktualisiere(pegel) {
    const spitzeLin = pegel?.spitze ?? 0;
    const rmsLin = pegel?.rms ?? 0;
    const gehalten = pegel?.gehalten ?? 0;

    // Gesetzt wird die Fuellung, nicht die Breite: der Farbverlauf muss an der Skala
    // kleben bleiben, sonst wanderte Rot mit dem Ausschlag. Das Stylesheet deckt sie
    // per transform auf (das Element rueckt herein, sein ::before mit dem Verlauf
    // zurueck).
    if (this.rms) {
      const wert = `${linearZuAnteil(rmsLin) * 100}%`;
      if (this.rms.style.getPropertyValue('--fuellung') !== wert) this.rms.style.setProperty('--fuellung', wert);
    }
    // Als Eigenschaft, nicht als `left`: Die Richtung entscheidet das Stylesheet.
    // Genau wie --fuellung darueber.
    if (this.spitze) {
      const wert = `${linearZuAnteil(spitzeLin) * 100}%`;
      if (this.spitze.style.getPropertyValue('--spitze') !== wert) this.spitze.style.setProperty('--spitze', wert);
      const zone = zoneVon(linearZuDb(spitzeLin));
      if (this.spitze.dataset.zone !== zone) this.spitze.dataset.zone = zone;
    }

    // Angeschrieben wird die Spitze, nicht der Effektivwert: sie sagt, wie nah
    // man an der Übersteuerung ist, und darum geht es beim Pegeln.
    if (this.zahl) {
      const text = dbText(linearZuDb(spitzeLin));
      if (this.zahl.textContent !== text) this.zahl.textContent = text;
    }

    // Der Wert stammt von vor der Klemmung, sonst stünde dort für immer genau 1,0 und
    // die Lampe wäre nutzlos. Nicht `hidden`: Die Lampe braucht ihren Platz auch dann,
    // wenn sie nicht leuchtet.
    if (this.clip) {
      const an = String(gehalten >= 1.0);
      if (this.clip.dataset.an !== an) this.clip.dataset.an = an;
    }
  }
}
