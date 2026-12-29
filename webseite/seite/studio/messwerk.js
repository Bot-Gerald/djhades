// Das Messwerk: rechnet in einem eigenen Faden aus dem Ton des Klangwerks die Messbilder der Gerätefenster, mit derselben
// Rust-Quelle wie das Programm. Bilder gibt es nur, solange ein Fenster zusieht, und in der Stille nur zwei je Sekunde.

const KOPF = 17, SIGNAL = 1, PLAETZE = 6;
const plaetze = Array.from({ length: PLAETZE }, () => ({ kode: 0, bilder: 0, seit: 0, still: 0 }));
let w = null, rate = 48000;

onmessage = async (e) => {
  const m = e.data;
  if (m.t === 'los') {
    rate = m.rate;
    w = (await WebAssembly.instantiate(m.kern, {})).instance.exports;
    w.mess_neu(rate);
    plaetze.forEach((p, i) => { if (p.bilder) w.mess_waehle(i, p.kode); });   // bestellt, während der Kern noch lud
    m.draht.onmessage = (x) => { stueck(x.data); m.draht.postMessage(x.data, [x.data]); };
    postMessage({ t: 'bereit' });
  } else if (m.t === 'schau') {
    Object.assign(plaetze[m.platz], { kode: m.kode, bilder: m.bilder, seit: Infinity, still: 0 });
    w?.mess_waehle(m.platz, m.kode);
  }
};

function stueck(puffer) {
  const k = new Float64Array(puffer, 0, KOPF), platz = k[0], p = plaetze[platz], frames = k[2];
  if (!w || !p.bilder || p.kode !== k[1]) return;
  new Float32Array(w.memory.buffer, w.mess_ton(), frames * 2).set(new Float32Array(puffer, KOPF * 8, frames * 2));
  new Float64Array(w.memory.buffer, w.mess_werte(), 14).set(k.subarray(3, 17));
  w.mess_nimm(platz, frames);
  p.seit += frames;
  // Steht alles still, genügen zwei Bilder je Sekunde; das nächste Signal kommt trotzdem sofort.
  const laeuft = k[5] > 0;
  if (p.seit < rate / p.bilder * (p.still > 30 && !laeuft && !laut(puffer, frames) ? p.bilder / 2 : 0.9)) return;
  p.seit = 0;
  const bild = new Uint8Array(w.memory.buffer, w.mess_bild(platz, p.bilder), w.mess_bytes()).slice().buffer;
  p.still = new Uint8Array(bild)[3] & SIGNAL ? 0 : p.still + 1;
  postMessage({ t: 'bild', platz, kode: p.kode, bild }, [bild]);
}

function laut(puffer, frames) {
  const x = new Float32Array(puffer, KOPF * 8, frames * 2);
  for (let i = 0; i < x.length; i += 7) if (Math.abs(x[i]) > 1e-5) return true;
  return false;
}
