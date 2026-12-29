import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ART = { html: 'text/html; charset=utf-8', js: 'text/javascript; charset=utf-8', css: 'text/css; charset=utf-8', json: 'application/json; charset=utf-8',
  wasm: 'application/wasm', svg: 'image/svg+xml', webp: 'image/webp', png: 'image/png', jpg: 'image/jpeg', ico: 'image/x-icon', wav: 'audio/wav', m4a: 'audio/mp4',
  txt: 'text/plain; charset=utf-8' };

/** Welches Stück der Datei der Browser will: [erstes, letztes Byte], null für die ganze Datei, false für „liegt nicht darin“. Ohne Teilabrufe
 *  kann ein <audio> nicht springen. Mehrere Stücke auf einmal und Unlesbares beantwortet die ganze Datei; das erlaubt der Standard. */
export function bereich(kopf, groesse) {
  const m = /^bytes=(\d*)-(\d*)$/.exec((kopf ?? '').trim());
  if (!m || (!m[1] && !m[2])) return null;
  if (!m[1]) return Number(m[2]) > 0 && groesse > 0 ? [Math.max(0, groesse - Number(m[2])), groesse - 1] : false;
  const von = Number(m[1]), bis = m[2] ? Number(m[2]) : Infinity;
  if (bis < von) return null;
  return von < groesse ? [von, Math.min(bis, groesse - 1)] : false;
}

/** Beantwortet Anfragen aus einem Ordner und aus keinem anderen. */
export function liefere(ordner) {
  return (frage, antwort) => {
    const nicht = () => { antwort.writeHead(404); antwort.end(); };
    let weg;
    try { weg = decodeURIComponent(new URL(frage.url, 'http://x').pathname); } catch { nicht(); return; }
    const datei = path.join(ordner, weg.endsWith('/') ? `${weg}index.html` : weg);
    if (weg.includes('\0') || !datei.startsWith(ordner + path.sep)) { nicht(); return; }
    fs.stat(datei, (fehler, stand) => {
      if (fehler || !stand.isFile()) { nicht(); return; }
      const kopf = { 'Content-Type': ART[path.extname(datei).slice(1).toLowerCase()] ?? 'application/octet-stream', 'Cache-Control': 'no-cache', 'Accept-Ranges': 'bytes' };
      const teil = frage.headers['if-range'] ? null : bereich(frage.headers.range, stand.size);
      if (teil === false) { antwort.writeHead(416, { ...kopf, 'Content-Range': `bytes */${stand.size}`, 'Content-Length': 0 }); antwort.end(); return; }
      const [von, bis] = teil ?? [0, stand.size - 1];
      antwort.writeHead(teil ? 206 : 200, { ...kopf, 'Content-Length': bis - von + 1, ...(teil ? { 'Content-Range': `bytes ${von}-${bis}/${stand.size}` } : {}) });
      if (frage.method === 'HEAD' || bis < von) { antwort.end(); return; }
      const strom = fs.createReadStream(datei, { start: von, end: bis });
      // Wer springt, lässt den alten Abruf fallen. Dann schließt sich auch die Datei.
      strom.on('error', () => antwort.destroy()); antwort.on('close', () => strom.destroy());
      strom.pipe(antwort);
    });
  };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const ORDNER = path.join(path.dirname(fileURLToPath(import.meta.url)), 'fertig'), ANSCHLUSS = Number(process.argv[2]) || 8140;
  if (!fs.existsSync(path.join(ORDNER, 'index.html'))) { console.error('Hier liegt keine fertige Seite. Erst „node webseite/bauen.mjs“ rufen.'); process.exit(1); }
  const server = http.createServer(liefere(ORDNER));
  server.on('error', (e) => { console.error(e.code === 'EADDRINUSE' ? `Anschluss ${ANSCHLUSS} ist belegt. Einen anderen nehmen: node webseite/ansehen.mjs ${ANSCHLUSS + 1}` : e.message); process.exitCode = 1; });
  server.listen(ANSCHLUSS, '127.0.0.1', () => console.log(`DJ HADES, die Webseite: http://127.0.0.1:${ANSCHLUSS}/  (Ende mit Strg + C)`));
}
