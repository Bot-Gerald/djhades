// Eine Standard-MIDI-Datei lesen, Format 0 und 1. Rein: Bytes hinein, Noten heraus, keine DOM, kein Paket.
const JE_VIERTEL = 960;
const NOTEN_MAX = 20000;
const KAPUTT = 'Die MIDI-Datei ist beschädigt.';

/** Namen stehen meist in UTF-8, in alten Dateien in der Windows-Tafel; Nullbytes und Umbrüche gehören nicht in ein Wort. */
function wortAus(bytes) {
  let t = '';
  try { t = new TextDecoder('utf-8', { fatal: true }).decode(bytes); } catch { t = new TextDecoder('windows-1252').decode(bytes); }
  return t.replace(/\p{Cc}+/gu, ' ').trim().slice(0, 60);
}

/**
 * Eine Spur mit mehreren Kanälen (Format 0) kommt je Kanal einzeln heraus, `name` ist dann leer: Er gehörte zum ganzen Stück.
 * @param {ArrayBuffer} puffer
 * @returns {{ bpm: number|null, spuren: { name: string, kanal: number, klang: number|null, noten: { start: number, dauer: number, ton: number, staerke: number }[] }[] }}
 * `kanal` ab 0, `klang` die Klangnummer 0 bis 127, `noten` nach Beginn geordnet
 */
export function liesMidi(puffer) {
  try { return lies(puffer); } catch (e) { throw e instanceof RangeError ? Error(KAPUTT) : e; }
}

function lies(puffer) {
  const d = new DataView(puffer);
  let o = 0, bpm = null, gesamt = 0;
  const marke = () => { let t = ''; for (let i = 0; i < 4; i++) t += String.fromCharCode(d.getUint8(o++)); return t; };
  if (puffer.byteLength < 14 || marke() !== 'MThd') throw Error('Das ist keine MIDI-Datei.');
  const kopf = d.getUint32(o), format = d.getUint16(o + 4), zahl = d.getUint16(o + 6), teilung = d.getUint16(o + 8);
  o += 4 + kopf;
  if (format > 1) throw Error('Diese MIDI-Datei enthält mehrere Stücke (Format 2).');
  if (!teilung || teilung & 0x8000) throw Error('Diese MIDI-Datei zählt in Sekunden statt in Schlägen.');
  const tick = (v) => Math.round(v * JE_VIERTEL / teilung), spuren = [];

  for (let gelesen = 0; gelesen < zahl && o + 8 <= d.byteLength;) {
    const art = marke(), lang = d.getUint32(o); o += 4;
    const ende = Math.min(d.byteLength, o + lang);
    // Fremde Blöcke zwischen den Spuren sind erlaubt und werden übersprungen.
    if (art !== 'MTrk') { o = ende; continue; }
    gelesen += 1;
    const zahlBis128 = () => { let v = 0; for (let i = 0; i < 4 && o < ende; i++) { const b = d.getUint8(o++); v = v << 7 | b & 127; if (!(b & 128)) return v; } throw Error(KAPUTT); };
    let zeit = 0, status = 0, name = '';
    /** Angeschlagene Töne je Kanal und Tonhöhe; derselbe Ton darf mehrfach liegen, der erste endet zuerst. */
    const offen = new Map(), jeKanal = new Map(), klang = new Map();
    const loslassen = (kanal, ton) => {
      const a = offen.get(kanal * 128 + ton)?.shift(); if (!a) return;
      if (++gesamt > NOTEN_MAX) throw Error('Die MIDI-Datei hat mehr als 20 000 Noten.');
      if (!jeKanal.has(kanal)) jeKanal.set(kanal, []);
      const start = tick(a.zeit); jeKanal.get(kanal).push({ start, dauer: Math.max(1, tick(zeit) - start), ton, staerke: a.staerke });
    };
    while (o < ende) {
      zeit += zahlBis128();
      const b = d.getUint8(o);
      if (b === 0xff) {
        o += 1; const was = d.getUint8(o++), n = zahlBis128(), ab = o; o += n;
        if (was === 0x2f) break;
        if (was === 3 && !name) name = wortAus(new Uint8Array(puffer, ab, n));
        if (was === 0x51 && n === 3 && bpm === null) { const us = d.getUint8(ab) << 16 | d.getUint8(ab + 1) << 8 | d.getUint8(ab + 2); if (us) bpm = Math.round(6e9 / us) / 100; }
        continue;
      }
      if (b === 0xf0 || b === 0xf7) { o += 1; const n = zahlBis128(); o += n; continue; }
      if (b > 0xf0) throw Error(KAPUTT);
      if (b & 128) { status = b; o += 1; } else if (!status) throw Error(KAPUTT);
      const art0 = status >> 4, kanal = status & 15, x = d.getUint8(o++) & 127, y = art0 === 12 || art0 === 13 ? 0 : d.getUint8(o++) & 127;
      // Ein Anschlag mit Stärke 0 ist ein Loslassen.
      if (art0 === 9 && y) { const k = kanal * 128 + x; if (!offen.has(k)) offen.set(k, []); offen.get(k).push({ zeit, staerke: y }); }
      else if (art0 === 8 || art0 === 9) loslassen(kanal, x);
      else if (art0 === 12 && !klang.has(kanal)) klang.set(kanal, x);
    }
    // Ein Ereignis, das über seine Spur hinausläuft: Ab da stimmt keine Stelle mehr.
    if (o > ende) throw Error(KAPUTT);
    // Was am Ende noch liegt, endet mit der Spur.
    for (const [k, l] of offen) while (l.length) loslassen(k >> 7, k & 127);
    for (const [kanal, noten] of [...jeKanal].sort((a, c) => a[0] - c[0])) spuren.push({ name: jeKanal.size > 1 ? '' : name, kanal, klang: klang.get(kanal) ?? null, noten: noten.sort((a, c) => a.start - c.start || a.ton - c.ton) });
    o = ende;
  }
  return { bpm, spuren };
}
