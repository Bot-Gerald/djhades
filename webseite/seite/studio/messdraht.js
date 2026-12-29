// Der Draht der Messbilder. Im Programm kommen sie über eine WebSocket-Verbindung von der Engine; hier rechnet sie das
// Messwerk nebenan.

/** So viele Quellen misst das Werk zugleich: das Gerät im Bild und die Kick dahinter, dazu hält `abgriff.js` nach einem Wechsel bis zu zwei alte
 *  Leitungen kurz warm. */
const PLAETZE = 6;
let bestelle = null;
const plaetze = Array(PLAETZE).fill(null);
const wartende = [];

const kodeVon = (q) => (q.quelle === 'spur' ? (1 << 16) | (255 << 8) | q.stimme : q.quelle === 'summe' ? 3 << 16 : 5 << 16);

export class Messdraht {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSED = 3;

  constructor() {
    this.readyState = Messdraht.CONNECTING;
    this.hoerer = { open: [], message: [], close: [], error: [] };
    this.platz = -1;
    this.kode = 0;
    queueMicrotask(() => { if (this.readyState !== Messdraht.CONNECTING) return; this.readyState = Messdraht.OPEN; this.melde('open', {}); });
  }
  addEventListener(art, fn) { this.hoerer[art]?.push(fn); }
  melde(art, e) { for (const fn of this.hoerer[art]) fn(e); }

  /** Bestellt eine Quelle: `{ quelle: 'spur', stimme, bilder }`. Eine andere auf demselben Draht löst die vorige ab. */
  send(satz) {
    const q = JSON.parse(satz);
    this.quelle = { ...q, kode: this.kode = kodeVon(q) };
    this.bilder = q.bilder;
    this.nimmPlatz();
  }
  nimmPlatz() {
    if (this.platz < 0) this.platz = plaetze.indexOf(null);
    if (this.platz < 0) { if (!wartende.includes(this)) wartende.push(this); return; }
    plaetze[this.platz] = this;
    bestelle?.(this.platz, this.quelle, this.bilder);
  }
  close() {
    if (this.readyState === Messdraht.CLOSED) return;
    this.readyState = Messdraht.CLOSED;
    if (this.platz >= 0) {
      plaetze[this.platz] = null; bestelle?.(this.platz, this.quelle, 0); this.platz = -1;
      wartende.shift()?.nimmPlatz();
    } else if (wartende.includes(this)) wartende.splice(wartende.indexOf(this), 1);
    queueMicrotask(() => this.melde('close', {}));
  }
}

/** Das Werk stellt sich vor. Zurück kommt, wohin es seine Bilder gibt; wer schon wartet, wird jetzt bestellt. */
export function stelleDraht(fn) {
  bestelle = fn;
  plaetze.forEach((d, i) => { if (d) fn(i, d.quelle, d.bilder); });
  return (platz, kode, bild) => { const d = plaetze[platz]; if (d?.kode === kode) d.melde('message', { data: bild }); };
}
