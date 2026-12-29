// Die Tracks als Tondateien für die Webseite: `ton/<kennung>.m4a` und `ton/ton.json`.
// Aufruf: node webseite/ton.mjs [Kennung ...], zum Beispiel hades110. Ohne Kennung alle sechs.
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { liefere } from './ansehen.mjs';

const HIER = path.dirname(fileURLToPath(import.meta.url)), BAUM = path.dirname(HIER), ZIEL = path.join(HIER, 'ton'), START = path.join(BAUM, 'ui', 'startprojekte');
const ARBEIT = path.join(os.tmpdir(), 'hades-webseite-ton');
const RATE = 48000, BITRATE = 256;
/** So laut wird jeder Track, wenn er dabei unter GIPFEL_DBTP bleibt. */
const ZIEL_LUFS = -16, GIPFEL_DBTP = -1;
/** Die fertigen Aufnahmen: Kennung → Pfad einer WAV. Die Datei bleibt auf dem Rechner, auf dem sie liegen. */
const MEISTER = path.join(HIER, 'meister.json');
const SPRUENGE = [0.13, 0.31, 0.5, 0.72, 0.9];
const warte = (ms) => new Promise((r) => { setTimeout(r, ms); });
const rund = (x, n = 2) => Number(x.toFixed(n)), db = (x) => 10 * Math.log10(Math.max(x, 1e-20));

// ── Engine ───────────────────────────────────────────────────────────────────
function findeProgramm() {
  const git = spawnSync('git', ['rev-parse', '--path-format=absolute', '--git-common-dir'], { cwd: BAUM, encoding: 'utf8', windowsHide: true }).stdout?.trim();
  const wurzel = [BAUM, ...(git ? [path.dirname(git)] : [])].find((w) => fs.existsSync(path.join(w, 'runtime', 'current.json')));
  const paket = wurzel ? path.join(wurzel, 'runtime', JSON.parse(fs.readFileSync(path.join(wurzel, 'runtime', 'current.json'), 'utf8').replace(/^\uFEFF/, '')).bundle) : null;
  const ordner = process.env.HADES_PROGRAMM ?? paket, baenke = process.env.HADES_KLANGBAENKE ?? (wurzel ? path.join(wurzel, 'klangbaenke') : null);
  if (!ordner || !fs.existsSync(path.join(ordner, 'hades-engine.exe'))) throw new Error('Kein gebautes Paket gefunden. HADES_PROGRAMM auf den Ordner mit hades-engine.exe setzen.');
  if (!baenke || !fs.existsSync(path.join(baenke, 'chor-frei'))) throw new Error('Keine Klangbänke gefunden. HADES_KLANGBAENKE auf den Ordner setzen.');
  return { ordner, baenke };
}

const freierAnschluss = () => new Promise((gut) => { const s = net.createServer(); s.listen(0, '127.0.0.1', () => { const { port } = s.address(); s.close(() => gut(port)); }); });

/** Eine stumme Engine mit eigenem Datenordner. `rechne(name, takte)` gibt den Pfad der fertigen WAV zurück. */
async function oeffneEngine(stuecke) {
  const { ordner, baenke } = findeProgramm(), daten = path.join(ARBEIT, 'daten'), port = await freierAnschluss(), log = path.join(ARBEIT, 'engine.log');
  fs.rmSync(daten, { recursive: true, force: true }); fs.mkdirSync(path.join(daten, 'projekte'), { recursive: true });
  for (const s of stuecke) fs.copyFileSync(path.join(START, s.datei), path.join(daten, 'projekte', `${s.titel}.projekt.json`));
  const umgebung = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^HADES_/i.test(k))), aus = fs.openSync(log, 'w');
  const engine = spawn(path.join(ordner, 'hades-engine.exe'), [], { cwd: ARBEIT, windowsHide: true, stdio: ['ignore', aus, aus], env: { ...umgebung, HADES_STUMM: '1', HADES_FENSTER: '0', HADES_ADDR: `127.0.0.1:${port}`,
    HADES_DATEN: daten, HADES_AUFNAHMEN: path.join(daten, 'aufnahmen'), HADES_KLANGBAENKE: baenke, HADES_UI_DIR: path.join(BAUM, 'ui') } });
  os.setPriority(engine.pid, os.constants.priority.PRIORITY_LOW);
  let da = false;
  for (let i = 0; i < 120 && !da && engine.exitCode === null; i += 1) { await warte(250); try { da = (await fetch(`http://127.0.0.1:${port}/laufzeit`)).ok; } catch { /* noch nicht */ } }
  if (!da || !fs.readFileSync(log, 'utf8').includes('stumm: Ausgabe wird genullt')) { engine.kill(); throw new Error(`Die Engine läuft nicht oder ist nicht stumm: ${log}`); }

  const agent = spawn(path.join(ordner, 'hades-mcp.exe'), ['--engine', `127.0.0.1:${port}`, '--rechte', 'lesen,analysieren,bearbeiten,exportieren'], { stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true, env: umgebung });
  const offen = new Map(); let rest = '', nummer = 0;
  agent.stdout.on('data', (d) => { rest += d; let i; while ((i = rest.indexOf('\n')) >= 0) { const z = rest.slice(0, i).trim(); rest = rest.slice(i + 1); if (!z) continue; const m = JSON.parse(z); offen.get(m.id)?.(m); offen.delete(m.id); } });
  const sende = (m) => agent.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', ...m })}\n`);
  const frage = (method, params) => new Promise((gut, schlecht) => { const id = nummer += 1; offen.set(id, gut); sende({ id, method, params }); setTimeout(() => { if (offen.delete(id)) schlecht(new Error(`${method}: keine Antwort`)); }, 60000).unref(); });
  await frage('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'webseite-ton', version: '1' } }); sende({ method: 'notifications/initialized' });
  const rufe = async (name, args) => { const a = (await frage('tools/call', { name, arguments: args })).result; return a?.structuredContent ?? JSON.parse(a?.content?.[0]?.text ?? 'null'); };
  const rechne = async (titel, takte) => {
    const auftrag = await rufe('beat_rendern', { projekt: titel, seqDeck: 'global', takte, name: `ton-${titel}` }), jobId = auftrag?.jobId ?? auftrag?.job?.jobId;
    if (!jobId) throw new Error(`${titel}: ${JSON.stringify(auftrag).slice(0, 400)}`);
    for (;;) { await warte(500); const s = await rufe('job_status', { jobId }); if (s?.ergebnis?.pfad) return s.ergebnis.pfad; if (!JSON.stringify(s).slice(0, 600).includes('laeuft')) throw new Error(`${titel}: ${JSON.stringify(s).slice(0, 400)}`); }
  };
  /** Eine fehlende Klangbank oder ein Gerät, das nicht mitkommt, meldet die Engine nur in ihrem Protokoll. */
  const warnungen = () => fs.readFileSync(log, 'utf8').split('\n').filter((z) => /\b(WARN|ERROR)\b/.test(z) && !z.includes('ws: WebSocket'));
  const schliesse = async () => { agent.stdin.end(); await warte(200); agent.kill(); engine.kill(); await warte(600); fs.closeSync(aus); };
  return { rechne, warnungen, schliesse };
}

// ── WAV und Messen ───────────────────────────────────────────────────────────
/** Liest eine WAV mit 32-Bit-Fließkomma, stereo, 48 kHz: [links, rechts]. */
function liesWav(datei) {
  const b = fs.readFileSync(datei);
  if (b.toString('latin1', 0, 4) !== 'RIFF' || b.readUInt16LE(20) !== 3 || b.readUInt16LE(22) !== 2 || b.readUInt32LE(24) !== RATE) throw new Error(`${datei}: keine WAV in 48 kHz, stereo, 32 Bit`);
  let a = 12; while (b.toString('latin1', a, a + 4) !== 'data') a += 8 + b.readUInt32LE(a + 4) + (b.readUInt32LE(a + 4) & 1);
  return trenne(new Float32Array(b.buffer.slice(b.byteOffset + a + 8, b.byteOffset + a + 8 + b.readUInt32LE(a + 4))));
}
/** Eine fertige Aufnahme in 48 kHz: WAV mit 16, 24 oder 32 Bit (ganz oder Gleitkomma), stereo, 44,1 oder 48 kHz. */
function liesMeister(datei) {
  const b = fs.readFileSync(datei); let a = 12, f = null;
  if (b.toString('latin1', 0, 4) !== 'RIFF') throw new Error(`${datei}: keine WAV`);
  while (b.toString('latin1', a, a + 4) !== 'data') { if (b.toString('latin1', a, a + 4) === 'fmt ') f = a + 8; a += 8 + b.readUInt32LE(a + 4) + (b.readUInt32LE(a + 4) & 1); }
  const art = b.readUInt16LE(f) === 0xfffe ? b.readUInt16LE(f + 24) : b.readUInt16LE(f), rate = b.readUInt32LE(f + 4), bits = b.readUInt16LE(f + 14), von = a + 8, je = bits / 8, n = Math.floor(Math.min(b.readUInt32LE(a + 4), b.length - von) / (2 * je));
  if (b.readUInt16LE(f + 2) !== 2 || ![44100, RATE].includes(rate)) throw new Error(`${datei}: ${b.readUInt16LE(f + 2)} Kanäle, ${rate} Hz`);
  const eine = art === 3 && bits === 32 ? (i) => b.readFloatLE(i) : art === 1 && bits === 16 ? (i) => b.readInt16LE(i) / 32768 : art === 1 && bits === 24 ? (i) => b.readIntLE(i, 3) / 8388608 : art === 1 && bits === 32 ? (i) => b.readInt32LE(i) / 2147483648 : null;
  if (!eine) throw new Error(`${datei}: Art ${art} mit ${bits} Bit`);
  const kanaele = [0, 1].map((k) => { const x = new Float32Array(n); for (let i = 0; i < n; i += 1) x[i] = eine(von + (2 * i + k) * je); return x; });
  return rate === RATE ? kanaele : kanaele.map(auf48);
}
/** 44,1 auf 48 kHz: 160 Zwischenstellen, je 80 Beiwerte, Kaiser-Fenster. Bis 20 kHz unverändert, die Spiegelbilder darüber liegen unter -100 dB. */
function auf48(x) {
  const L = 160, M = 147, T = 80, H = T / 2, ecke = 22050 / 44100, i0 = (v) => { let s = 1, g = 1; for (let k = 1; k < 40; k += 1) { g *= (v / (2 * k)) ** 2; s += g; } return s; }, beta = 10.06;
  const satz = Array.from({ length: L }, (_, p) => { const k = Float64Array.from({ length: T }, (_x, i) => { const t = i - H + 1 - p / L, w = t / H; return Math.abs(w) >= 1 ? 0 : 2 * ecke * (t === 0 ? 1 : Math.sin(2 * Math.PI * ecke * t) / (2 * Math.PI * ecke * t)) * i0(beta * Math.sqrt(1 - w * w)) / i0(beta); }), s = k.reduce((a, v) => a + v, 0); return k.map((v) => v / s); });
  const n = Math.floor(x.length * L / M), aus = new Float32Array(n);
  for (let i = 0; i < n; i += 1) { const u = i * M, a = Math.floor(u / L), k = satz[u % L]; let s = 0; for (let j = 0; j < T; j += 1) s += k[j] * (x[a + j - H + 1] ?? 0); aus[i] = s; }
  return aus;
}
/** Bringt ein Stück mit einem einzigen Pegel auf ZIEL_LUFS, höchstens so weit, dass die Spitze unter GIPFEL_DBTP bleibt. Gibt den Pegel in dB. */
function pegele(kanaele) {
  const gewinn = Math.min(ZIEL_LUFS - lufs(kanaele), GIPFEL_DBTP - 0.2 - spitzeDbtp(kanaele)), v = 10 ** (gewinn / 20);
  for (const x of kanaele) for (let i = 0; i < x.length; i += 1) x[i] *= v;
  return gewinn;
}

/** Die WAV mit Stille davor und dahinter. Ein AAC-Rahmen entsteht erst aus der Überlappung mit seinem Nachbarn: Ohne einen davor wären die ersten 11 ms Matsch,
 *  und dort schlägt oft schon die Kick. Die Schnittliste der fertigen Datei nimmt die Stille wieder weg. */
const POLSTER = 2048;
function schreibeGepolstert([l, r], ziel) {
  const n = l.length + 2 * POLSTER, b = Buffer.alloc(44 + n * 8), x = new Float32Array(b.buffer, b.byteOffset + 44, n * 2);
  b.write('RIFF', 0, 'latin1'); b.writeUInt32LE(36 + n * 8, 4); b.write('WAVEfmt ', 8, 'latin1'); b.writeUInt32LE(16, 16); b.writeUInt16LE(3, 20); b.writeUInt16LE(2, 22); b.writeUInt32LE(RATE, 24); b.writeUInt32LE(RATE * 8, 28);
  b.writeUInt16LE(8, 32); b.writeUInt16LE(32, 34); b.write('data', 36, 'latin1'); b.writeUInt32LE(n * 8, 40);
  for (let i = 0; i < l.length; i += 1) { x[2 * (i + POLSTER)] = l[i]; x[2 * (i + POLSTER) + 1] = r[i]; }
  fs.writeFileSync(ziel, b);
}
function trenne(x) { const n = x.length >> 1, l = new Float32Array(n), r = new Float32Array(n); for (let i = 0; i < n; i += 1) { l[i] = x[2 * i]; r[i] = x[2 * i + 1]; } return [l, r]; }

/** Lautheit nach ITU-R BS.1770: K-Bewertung, Blöcke zu 400 ms, absolutes und relatives Tor. Die Beiwerte gelten für 48 kHz. */
function lufs(kanaele) {
  const schritt = RATE / 10, n = Math.floor(kanaele[0].length / schritt), teile = new Float64Array(n);
  for (const x of kanaele) {
    let a1 = 0, a2 = 0, b1 = 0, b2 = 0;
    for (let k = 0; k < n; k += 1) {
      let e = 0;
      for (let i = k * schritt; i < (k + 1) * schritt; i += 1) {
        const v = x[i] + 1.69065929318241 * a1 - 0.73248077421585 * a2, y = 1.53512485958697 * v - 2.69169618940638 * a1 + 1.19839281085285 * a2; a2 = a1; a1 = v;
        const w = y + 1.99004745483398 * b1 - 0.99007225036621 * b2, z = w - 2 * b1 + b2; b2 = b1; b1 = w; e += z * z;
      }
      teile[k] += e / schritt;
    }
  }
  const bloecke = []; for (let k = 0; k + 4 <= n; k += 1) bloecke.push((teile[k] + teile[k + 1] + teile[k + 2] + teile[k + 3]) / 4);
  const mittel = (a) => a.reduce((s, v) => s + v, 0) / Math.max(1, a.length), laut = (e) => -0.691 + db(e), offen = bloecke.filter((e) => laut(e) > -70), grenze = laut(mittel(offen)) - 10;
  return laut(mittel(offen.filter((e) => laut(e) > grenze)));
}

/** Spitze zwischen den Abtastwerten: achtfach überabgetastet, gerechnet nur dort, wo sie überhaupt liegen kann (6 dB unter der größten Probe). */
const FEIN = 8, BREIT = 24, SINC = Array.from({ length: FEIN }, (_, p) => Float64Array.from({ length: 2 * BREIT }, (_x, i) => { const t = i - BREIT + 1 - p / FEIN; return (t === 0 ? 1 : Math.sin(Math.PI * t) / (Math.PI * t)) * Math.cos(Math.PI * t / (2 * BREIT)) ** 2; }));
function spitzeDbtp(kanaele) {
  let gipfel = 0; for (const x of kanaele) for (let i = 0; i < x.length; i += 1) if (Math.abs(x[i]) > gipfel) gipfel = Math.abs(x[i]);
  const ab = gipfel / 2;
  for (const x of kanaele) for (let i = BREIT; i < x.length - BREIT - 1; i += 1) {
    if (Math.abs(x[i]) < ab && Math.abs(x[i + 1]) < ab) continue;
    for (let p = 1; p < FEIN; p += 1) { let s = 0; const k = SINC[p]; for (let j = 0; j < k.length; j += 1) s += k[j] * x[i + j - BREIT + 1]; if (Math.abs(s) > gipfel) gipfel = Math.abs(s); }
  }
  return 20 * Math.log10(Math.max(gipfel, 1e-10));
}

/** Schnelle Fouriertransformation am Ort, Länge eine Zweierpotenz. */
function fft(re, im) {
  const n = re.length;
  for (let i = 1, j = 0; i < n; i += 1) { let b = n >> 1; for (; j & b; b >>= 1) j ^= b; j ^= b; if (i < j) { [re[i], re[j]] = [re[j], re[i]]; [im[i], im[j]] = [im[j], im[i]]; } }
  for (let l = 2; l <= n; l <<= 1) {
    const h = l >> 1, wr = Float64Array.from({ length: h }, (_, k) => Math.cos(-2 * Math.PI * k / l)), wi = Float64Array.from({ length: h }, (_, k) => Math.sin(-2 * Math.PI * k / l));
    for (let i = 0; i < n; i += l) for (let k = 0; k < h; k += 1) { const a = i + k, b = a + h, x = re[b] * wr[k] - im[b] * wi[k], y = re[b] * wi[k] + im[b] * wr[k]; re[b] = re[a] - x; im[b] = im[a] - y; re[a] += x; im[a] += y; }
  }
}

/** Wo in `ganz` liegt `teil`? Gesucht wird `spanne` Proben um `etwa` herum. Gibt die Stelle (auf Bruchteile einer Probe) und die Güte 0 bis 1. */
function findeStelle(ganz, teil, etwa, spanne) {
  const m = teil.length; let n = 1; while (n < m + 2 * spanne) n <<= 1;
  const ar = new Float64Array(n), ai = new Float64Array(n), br = new Float64Array(n), bi = new Float64Array(n), von = etwa - spanne;
  for (let i = 0; i < m + 2 * spanne; i += 1) ar[i] = ganz[von + i] ?? 0;
  br.set(teil); fft(ar, ai); fft(br, bi);
  for (let i = 0; i < n; i += 1) { const x = ar[i] * br[i] + ai[i] * bi[i], y = ai[i] * br[i] - ar[i] * bi[i]; ar[i] = x; ai[i] = -y; }
  fft(ar, ai);
  let k = 0; for (let i = 1; i <= 2 * spanne; i += 1) if (ar[i] > ar[k]) k = i;
  const a = ar[k - 1] ?? ar[k], b = ar[k], c = ar[k + 1], fein = k > 0 && 2 * b - a - c > 0 ? 0.5 * (c - a) / (2 * b - a - c) : 0;
  let e = 0, f = 0; for (let i = 0; i < m; i += 1) { e += teil[i] ** 2; f += (ganz[von + k + i] ?? 0) ** 2; }
  return { stelle: von + k + fein, guete: b / n / Math.sqrt(e * f + 1e-30) };
}

/** Pegel je Band im Original und in der dekodierten Datei, dazu der Rest ihrer Differenz, in dB. `versatz`: Proben, die die Datei später liegt. */
const BAENDER = [[20, 120], [120, 500], [500, 2000], [2000, 5000], [5000, 8000], [8000, 11000], [11000, 14000], [14000, 16000], [16000, 18000], [18000, 20000]];
function vergleicheBaender(original, datei, versatz) {
  const N = 2048, fenster = Float64Array.from({ length: N }, (_, i) => 0.5 - 0.5 * Math.cos(2 * Math.PI * i / N)), o = new Float64Array(N / 2), d = new Float64Array(N / 2), r = new Float64Array(N / 2);
  for (const k of [0, 1]) for (let a = Math.max(0, -versatz); a + N <= original[k].length && a + versatz + N <= datei[k].length; a += N * 2) {
    const x = new Float64Array(N), y = new Float64Array(N);
    for (let i = 0; i < N; i += 1) { x[i] = original[k][a + i] * fenster[i]; y[i] = datei[k][a + versatz + i] * fenster[i]; }
    fft(x, y); // zwei reelle Signale in einem Durchgang
    for (let i = 1; i < N / 2; i += 1) { const j = N - i, xr = (x[i] + x[j]) / 2, xi = (y[i] - y[j]) / 2, yr = (y[i] + y[j]) / 2, yi = (x[j] - x[i]) / 2; o[i] += xr * xr + xi * xi; d[i] += yr * yr + yi * yi; r[i] += (xr - yr) ** 2 + (xi - yi) ** 2; }
  }
  const gesamt = o.reduce((s, v) => s + v, 0), summe = (a, [u, v]) => { let s = 0; for (let i = Math.ceil(u * N / RATE); i < v * N / RATE; i += 1) s += a[i]; return s; };
  return BAENDER.map((b) => ({ band: `${b[0]}–${b[1]} Hz`, anteilDb: rund(db(summe(o, b) / gesamt), 1), abweichungDb: rund(db(summe(d, b) / summe(o, b)), 2), restDb: rund(db(summe(r, b) / summe(o, b)), 1) }));
}

/** Wie weit liegt die Abweichung unter dem Original, in einem kurzen Stück? */
function restDb(original, datei, versatz, von, n) {
  let o = 0, r = 0; for (const k of [0, 1]) for (let i = von; i < von + n; i += 1) { o += original[k][i] ** 2; r += (original[k][i] - (datei[k][i + versatz] ?? 0)) ** 2; }
  return rund(db(r / Math.max(o, 1e-12)), 1);
}

// ── Die Datei ordnen ─────────────────────────────────────────────────────────
const HUELLEN = new Set(['moov', 'trak', 'mdia', 'minf', 'stbl']);
/** Die Atome einer MP4-Datei von `von` bis `bis`: [{ art, kopf, von, bis }]. */
export function liesAtome(b, von = 0, bis = b.length) {
  const aus = [];
  for (let a = von; a + 8 <= bis;) {
    let n = b.readUInt32BE(a), kopf = 8; if (n === 1) { n = Number(b.readBigUInt64BE(a + 8)); kopf = 16; } else if (n === 0) n = bis - a;
    if (n < kopf || a + n > bis) throw new Error(`Atom bei ${a} hat die Länge ${n}`);
    aus.push({ art: b.toString('latin1', a + 4, a + 8), kopf, von: a, bis: a + n }); a += n;
  }
  return aus;
}
const atom = (art, ...teile) => { const inhalt = Buffer.concat(teile), k = Buffer.alloc(8); k.writeUInt32BE(inhalt.length + 8); k.write(art, 4, 'latin1'); return Buffer.concat([k, inhalt]); };

/**
 * Setzt die Datei neu zusammen: ftyp, moov, mdat. Der Ton selbst bleibt Byte für Byte. Die Schnittliste (`elst`) sagt jedem Spieler, dass das
 * Stück `vorlauf` Proben nach dem Anfang beginnt und `frames` lang ist.
 */
export function ordneAtome(b, vorlauf, frames) {
  const oben = liesAtome(b), suche = (art) => { const f = oben.filter((x) => x.art === art); if (f.length !== 1) throw new Error(`${art} steht ${f.length}-mal da`); return f[0]; };
  const ftyp = suche('ftyp'), moov = suche('moov'), mdat = suche('mdat');
  if (liesAtome(b, moov.von + 8, moov.bis).filter((x) => x.art === 'trak').length !== 1) throw new Error('mehr als eine Spur');
  // Windows lässt vor dem ersten Rahmen acht Bytes Platz, für den Fall, dass die Länge nicht in 32 Bit passt. Sie bleiben weg.
  const inneres = (x, art) => liesAtome(b, x.von + x.kopf, x.bis).find((y) => y.art === art), liste = ['trak', 'mdia', 'minf', 'stbl'].reduce(inneres, moov), adressen = inneres(liste, 'stco') ?? inneres(liste, 'co64');
  const anfang = adressen.art === 'stco' ? b.readUInt32BE(adressen.von + 16) : Number(b.readBigUInt64BE(adressen.von + 16)), ton = b.subarray(anfang, mdat.bis);
  if (anfang < mdat.von + mdat.kopf || anfang > mdat.von + mdat.kopf + 8) throw new Error(`Der Ton beginnt bei ${anfang}`);
  const schnitt = Buffer.alloc(20); schnitt.writeUInt32BE(1, 4); schnitt.writeUInt32BE(frames, 8); schnitt.writeInt32BE(vorlauf, 12); schnitt.writeInt16BE(1, 16);
  const baue = (versatz) => {
    const geh = (x) => {
      const inhalt = Buffer.from(b.subarray(x.von + x.kopf, x.bis));
      if (HUELLEN.has(x.art)) return atom(x.art, ...liesAtome(b, x.von + x.kopf, x.bis).filter((y) => !['udta', 'uuid', 'edts', 'free'].includes(y.art)).flatMap((y) => (y.art === 'tkhd' ? [geh(y), atom('edts', atom('elst', schnitt))] : [geh(y)])));
      if (['mvhd', 'tkhd', 'mdhd'].includes(x.art)) {
        if (inhalt[0] !== 0) throw new Error(`${x.art} in unbekannter Fassung`);
        inhalt.fill(0, 4, 12);
        if (x.art !== 'tkhd' && inhalt.readUInt32BE(12) !== RATE) throw new Error(`${x.art} zählt nicht in ${RATE}`);
        if (x.art !== 'mdhd') inhalt.writeUInt32BE(frames, x.art === 'mvhd' ? 16 : 20);
      }
      if (x.art === 'stco') for (let i = 0; i < inhalt.readUInt32BE(4); i += 1) inhalt.writeUInt32BE(inhalt.readUInt32BE(8 + 4 * i) + versatz, 8 + 4 * i);
      if (x.art === 'co64') for (let i = 0; i < inhalt.readUInt32BE(4); i += 1) inhalt.writeBigUInt64BE(inhalt.readBigUInt64BE(8 + 8 * i) + BigInt(versatz), 8 + 8 * i);
      return atom(x.art, inhalt);
    };
    return geh(moov);
  };
  const kopf = b.subarray(ftyp.von, ftyp.bis), laenge = kopf.length + baue(0).length + 8;
  return Buffer.concat([kopf, baue(laenge - anfang), atom('mdat', ton)]);
}

/** Wirft, wenn der Kopf nicht vorn steht, eine Tonadresse danebenzeigt oder Text darin ist, der nicht hineingehört. */
export function pruefeDatei(b) {
  const oben = liesAtome(b), arten = oben.map((x) => x.art).join(' '); if (arten !== 'ftyp moov mdat') throw new Error(`Reihenfolge ${arten}`);
  const alle = []; const geh = (von, bis) => { for (const x of liesAtome(b, von, bis)) { alle.push(x); if (HUELLEN.has(x.art) || x.art === 'edts') geh(x.von + x.kopf, x.bis); } }; geh(0, b.length);
  const fremd = alle.filter((x) => ['udta', 'uuid', 'meta', 'ilst', 'free'].includes(x.art)); if (fremd.length) throw new Error(`Beiwerk: ${fremd.map((x) => x.art)}`);
  const hole = (art) => alle.find((x) => x.art === art), stco = hole('stco'), stsz = hole('stsz'), stsc = hole('stsc'), mdat = hole('mdat');
  const bloecke = b.readUInt32BE(stco.von + 12), bilder = b.readUInt32BE(stsz.von + 16), fest = b.readUInt32BE(stsz.von + 12); let summe = 0; for (let i = 0; i < bilder; i += 1) summe += fest || b.readUInt32BE(stsz.von + 20 + 4 * i);
  if (b.readUInt32BE(stco.von + 16) !== mdat.von + 8) throw new Error('Der erste Block liegt nicht am Anfang der Tondaten');
  if (bloecke === 1 && b.readUInt32BE(stsc.von + 20) !== bilder) throw new Error('Blockliste und Zahl der AAC-Rahmen passen nicht');
  if (summe !== mdat.bis - mdat.von - 8) throw new Error(`Rahmen ${summe} Bytes, Tondaten ${mdat.bis - mdat.von - 8}`);
  return { kopfBytes: mdat.von, tonBytes: summe, rahmen: bilder };
}

function kodiere(wav, ziel, kbit) {
  const l = spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(HIER, 'ton-aac.ps1'), '-Quelle', path.resolve(wav), '-Ziel', path.resolve(ziel), '-Bitrate', String(kbit * 1000)], { encoding: 'utf8', windowsHide: true });
  if (l.status !== 0) throw new Error(`AAC: ${l.stdout} ${l.stderr}`);
  return fs.readFileSync(ziel);
}

// ── Chrome ───────────────────────────────────────────────────────────────────
/** Ein kopfloses Chrome an einem Server über `ordner`. `dekodiere(name)` gibt [links, rechts], wie der Browser sie hört; `springe(name, sekunden)` misst Sprünge. */
export async function oeffneBrowser(ordner) {
  const gib = liefere(path.resolve(ordner)), ablage = path.join(ARBEIT, 'ablage.f32');
  const server = http.createServer((frage, antwort) => {
    if (frage.method === 'POST') { const f = fs.createWriteStream(ablage); frage.pipe(f); f.on('finish', () => { antwort.writeHead(204); antwort.end(); }); return; }
    if (frage.url === '/') { antwort.writeHead(200, { 'Content-Type': 'text/html' }); antwort.end('<!doctype html><title>Messung</title>'); return; }
    if (frage.url === '/mitschnitt.js') { antwort.writeHead(200, { 'Content-Type': 'text/javascript' }); antwort.end("registerProcessor('mitschnitt', class extends AudioWorkletProcessor { process([e]) { this.port.postMessage([currentFrame, e[0]?.slice() ?? null]); return true; } });"); return; }
    gib(frage, antwort);
  });
  await new Promise((gut) => { server.listen(0, '127.0.0.1', gut); });
  const profil = fs.mkdtempSync(path.join(ARBEIT, 'chrome-')), chrome = process.env.HADES_CHROME ?? ['C:/Program Files/Google/Chrome/Application/chrome.exe', 'C:/Program Files (x86)/Google/Chrome/Application/chrome.exe'].find((p) => fs.existsSync(p));
  if (!chrome) throw new Error('Chrome fehlt. HADES_CHROME auf chrome.exe setzen.');
  const c = spawn(chrome, ['--headless=new', `--user-data-dir=${profil}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', '--mute-audio', '--autoplay-policy=no-user-gesture-required', '--disable-renderer-backgrounding', '--disable-background-timer-throttling', 'about:blank'], { stdio: 'ignore', windowsHide: true });
  os.setPriority(c.pid, os.constants.priority.PRIORITY_BELOW_NORMAL);
  const datei = path.join(profil, 'DevToolsActivePort'); for (let i = 0; i < 150 && !(fs.existsSync(datei) && fs.readFileSync(datei, 'utf8').includes('\n')); i += 1) await warte(100);
  const ziel = (await (await fetch(`http://127.0.0.1:${fs.readFileSync(datei, 'utf8').split('\n')[0]}/json`)).json()).find((t) => t.type === 'page'), ws = new WebSocket(ziel.webSocketDebuggerUrl); await new Promise((r) => { ws.onopen = r; });
  let nummer = 0; const offen = new Map(); ws.onmessage = (e) => { const m = JSON.parse(e.data), o = offen.get(m.id); if (!o) return; offen.delete(m.id); if (m.error) o[1](new Error(m.error.message)); else o[0](m.result); };
  const cdp = (method, params = {}) => new Promise((gut, schlecht) => { const id = nummer += 1; offen.set(id, [gut, schlecht]); ws.send(JSON.stringify({ id, method, params })); });
  const js = async (text) => { const r = await cdp('Runtime.evaluate', { expression: `(async()=>{${text}})()`, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text); return r.result.value; };
  await cdp('Page.enable'); await cdp('Page.navigate', { url: `http://127.0.0.1:${server.address().port}/` });
  for (let i = 0; i < 60; i += 1) { await warte(100); if (await js("return document.title === 'Messung' && document.readyState === 'complete'").catch(() => false)) break; }
  const dekodiere = async (name) => {
    await js(`const b = await new OfflineAudioContext(2, 1, ${RATE}).decodeAudioData(await (await fetch('/${name}')).arrayBuffer());
      if (b.numberOfChannels !== 2) throw new Error('nicht stereo'); const l = b.getChannelData(0), r = b.getChannelData(1), x = new Float32Array(2 * b.length); for (let i = 0; i < b.length; i += 1) { x[2 * i] = l[i]; x[2 * i + 1] = r[i]; }
      await fetch('/ablage', { method: 'POST', body: x });`);
    const b = fs.readFileSync(ablage); fs.rmSync(ablage); return trenne(new Float32Array(b.buffer.slice(b.byteOffset, b.byteOffset + b.length)));
  };
  // Der Mitschnitt zählt Proben, das Element nennt seine Zeit: Aus beidem folgt, welche Stelle klingt und welche es zu spielen meint.
  const springe = async (name, sekunden) => JSON.parse(await js(`const k = new AudioContext({ sampleRate: ${RATE} }); await k.audioWorklet.addModule('/mitschnitt.js'); await k.resume();
    const a = new Audio('/${name}'); a.preload = 'auto'; const q = k.createMediaElementSource(a), m = new AudioWorkletNode(k, 'mitschnitt', { channelCount: 1, channelCountMode: 'explicit' }); q.connect(m).connect(k.destination);
    let stuecke = []; m.port.onmessage = (e) => { stuecke.push(e.data); }; await new Promise((g, s) => { a.oncanplay = g; a.onerror = () => s(new Error('Element: ' + a.error.message)); });
    const warte = (ms) => new Promise((g) => setTimeout(g, ms)), aus = { dauer: a.duration, spruenge: [] }; await a.play(); await warte(400);
    for (const s of ${JSON.stringify(sekunden)}) {
      const t0 = performance.now(), da = new Promise((g) => { a.onseeked = g; }); a.currentTime = s; await da; const sprungMs = performance.now() - t0; await warte(300); stuecke = [];
      const uhren = []; for (let i = 0; i < 60; i += 1) { uhren.push([k.currentTime, a.currentTime]); await warte(20); }
      const x = stuecke.filter((y) => y[1]), ab = x[0][0], w = new Float32Array(x.at(-1)[0] - ab + 128); for (const [f, y] of x) w.set(y, f - ab);
      let t = ''; const roh = new Uint8Array(w.buffer); for (let i = 0; i < roh.length; i += 4096) t += String.fromCharCode(...roh.subarray(i, i + 4096)); aus.spruenge.push({ soll: s, sprungMs, ab: ab / ${RATE}, uhren, ton: btoa(t) });
    }
    a.pause(); a.removeAttribute('src'); a.load(); await k.close(); return JSON.stringify(aus);`));
  const schliesse = async () => { try { await cdp('Browser.close'); } catch { /* schon zu */ } await warte(500); c.kill(); server.closeAllConnections(); server.close(); await warte(200); try { fs.rmSync(profil, { recursive: true, force: true }); } catch { /* geht mit dem Arbeitsordner */ } };
  return { dekodiere, springe, schliesse, js };
}

const mono = ([l, r]) => { const m = new Float32Array(l.length); for (let i = 0; i < m.length; i += 1) m[i] = (l[i] + r[i]) / 2; return m; };

/** Wie viele Proben später liegt die dekodierte Datei gegen die WAV? An fünf Stellen gemessen; sie müssen sich einig sein. */
function messeVersatz(original, datei) {
  const o = mono(original), d = mono(datei), lang = RATE * 2, orte = [0.02, 0.25, 0.5, 0.75, 0.93].map((a) => Math.round(a * o.length));
  const funde = orte.map((a) => ({ ...findeStelle(d, o.subarray(a, a + lang), a, 8192), a })).filter((f) => f.guete > 0.9).map((f) => f.stelle - f.a);
  if (funde.length < 3 || Math.max(...funde) - Math.min(...funde) > 2) throw new Error(`Kein eindeutiger Versatz: ${funde}`);
  return funde.sort((x, y) => x - y)[funde.length >> 1];
}

/** Prüft die Sprünge gegen die WAV: Wo liegt der Mitschnitt wirklich, und was sagt das Element zur selben Zeit? */
function werteSpruenge(original, mitschnitt) {
  const o = mono(original);
  return mitschnitt.spruenge.map(({ soll, sprungMs, ab, uhren, ton }) => {
    const roh = Buffer.from(ton, 'base64'), x = new Float32Array(roh.buffer.slice(roh.byteOffset, roh.byteOffset + roh.length)).subarray(0, RATE), etwa = Math.round((uhren[0][1] - (uhren[0][0] - ab)) * RATE);
    // Techno wiederholt sich: Einen Schlag daneben klingt es fast gleich. Darum einmal eng gesucht und einmal eine Sekunde weit, und die genauere Stelle gilt.
    const f = [RATE / 20, RATE].map((spanne) => findeStelle(o, x, etwa, spanne)).sort((u, v) => v.guete - u.guete)[0];
    const abstand = uhren.map(([k, a]) => 1000 * (f.stelle / RATE + (k - ab) - a)).sort((u, v) => u - v);
    return { sollS: rund(soll, 3), guete: rund(f.guete, 4), uhrGegenTonMs: rund(abstand[abstand.length >> 1], 1), streuungMs: rund(abstand.at(-4) - abstand[3], 1), sprungMs: Math.round(sprungMs) };
  });
}

// ── Ablauf ───────────────────────────────────────────────────────────────────
async function lauf() {
  const worte = process.argv.slice(2), schalter = (n) => { const i = worte.indexOf(n); if (i < 0) return null; const w = worte[i + 1]; worte.splice(i, 2); return w; }, raten = schalter('--raten')?.split(',').map(Number) ?? null;
  const behalten = worte.includes('--behalten'), wahl = worte.filter((w) => !w.startsWith('--')), alle = JSON.parse(fs.readFileSync(path.join(START, 'verzeichnis.json'), 'utf8')).projekte;
  const fremd = wahl.filter((w) => !alle.some((s) => s.kennung === w)); if (fremd.length) throw new Error(`Unbekannt: ${fremd}. Es gibt ${alle.map((s) => s.kennung).join(', ')}.`);
  const stuecke = alle.filter((s) => !wahl.length || wahl.includes(s.kennung));
  fs.mkdirSync(ARBEIT, { recursive: true }); fs.mkdirSync(ZIEL, { recursive: true });
  const meister = fs.existsSync(MEISTER) ? JSON.parse(fs.readFileSync(MEISTER, 'utf8')) : {}, wavOrt = (s) => path.join(ARBEIT, `${s.kennung}.wav`), fehlt = stuecke.filter((s) => !meister[s.kennung] && !(behalten && fs.existsSync(wavOrt(s))));
  let engine = null, browser = null;
  try {
    if (fehlt.length) {
      engine = await oeffneEngine(fehlt);
      for (const s of fehlt) { const t = Date.now(), p = await engine.rechne(s.titel, s.muster[0].takte); fs.rmSync(wavOrt(s), { force: true }); fs.renameSync(p, wavOrt(s)); console.log(`${s.titel}: gerechnet in ${Math.round((Date.now() - t) / 1000)} s`); }
      for (const z of engine.warnungen()) console.log(`  Engine: ${z.slice(0, 300)}`);
      await engine.schliesse(); engine = null;
    }
    browser = await oeffneBrowser(ARBEIT);
    const verzeichnis = path.join(ZIEL, 'ton.json'), bisher = fs.existsSync(verzeichnis) ? JSON.parse(fs.readFileSync(verzeichnis, 'utf8')).stuecke : {};
    for (const s of stuecke) {
      const { takte, bpm, doppelzeit } = s.muster[0], takteS = takte * 240 / (doppelzeit ? bpm / 2 : bpm), fertig = !!meister[s.kennung], original = fertig ? liesMeister(meister[s.kennung]) : liesWav(wavOrt(s)), gewinn = pegele(original), frames = original[0].length;
      // Eine fertige Aufnahme darf ein Stück vor dem letzten Taktstrich enden, eine gerechnete nicht.
      if (frames / RATE < takteS - (fertig ? 1 : 0.01)) throw new Error(`${s.titel}: ${frames / RATE} s gerechnet, ${takteS} s erwartet`);
      const ende = Math.max(...original.map((x) => x.subarray(-48).reduce((m, v) => Math.max(m, Math.abs(v)), 0))); if (ende > 0.002 && !fertig) throw new Error(`${s.titel}: Das Ende reißt ab (${rund(20 * Math.log10(ende), 1)} dBFS)`);
      // Der Vorlauf des Kodierers: einmal ohne Schnittliste dekodieren und messen.
      const fertige = async (kbit) => {
        schreibeGepolstert(original, path.join(ARBEIT, 'gepolstert.wav'));
        const roh = kodiere(path.join(ARBEIT, 'gepolstert.wav'), path.join(ARBEIT, 'roh.m4a'), kbit), vorlauf = Math.round(messeVersatz(original, await browser.dekodiere('roh.m4a'))), datei = ordneAtome(roh, vorlauf, frames), name = `${s.kennung}-${kbit}.m4a`;
        fs.writeFileSync(path.join(ARBEIT, name), datei); return { name, datei, vorlauf, gehoert: await browser.dekodiere(name) };
      };
      if (raten) {
        for (const kbit of raten) { const f = await fertige(kbit), v = Math.round(messeVersatz(original, f.gehoert)); console.log(`${s.titel} ${kbit} kbit/s, ${rund(f.datei.length / 1e6)} MB`); console.log(vergleicheBaender(original, f.gehoert, v).map((b) => `  ${b.band.padEnd(16)} Anteil ${String(b.anteilDb).padStart(6)} dB   Pegel ${String(b.abweichungDb).padStart(6)} dB   Rest ${String(b.restDb).padStart(6)} dB`).join('\n')); }
        continue;
      }
      const { name, datei, vorlauf, gehoert } = await fertige(BITRATE), kopf = pruefeDatei(datei), versatz = messeVersatz(original, gehoert), anfang = restDb(original, gehoert, Math.round(versatz), 0, 1024), laut = lufs(gehoert), spitze = spitzeDbtp(gehoert);
      const dauer = frames / RATE, mitschnitt = await browser.springe(name, SPRUENGE.map((a) => a * dauer)), spruenge = werteSpruenge(original, mitschnitt);
      if (Math.abs(versatz) > 48 || gehoert[0].length !== frames) throw new Error(`${s.titel}: Die Schnittliste wirkt nicht: ${versatz} Proben daneben, ${gehoert[0].length} von ${frames}`);
      if (anfang > -15) throw new Error(`${s.titel}: Der erste Schlag ist beschädigt (Rest ${anfang} dB)`);
      for (const x of spruenge) if (x.guete < 0.9 || Math.abs(x.uhrGegenTonMs) > 60) throw new Error(`${s.titel}: Sprung daneben ${JSON.stringify(x)}`);
      fs.copyFileSync(path.join(ARBEIT, name), path.join(ZIEL, `${s.kennung}.m4a`));
      bisher[s.kennung] = { datei: `${s.kennung}.m4a`, bytes: datei.length, dauerS: rund(dauer, 3), taktEins: rund(versatz / RATE, 5), bpm, takte, sekundenJeTakt: rund(takteS / takte, 6), taktende: rund(takteS, 3),
        quelle: fertig ? 'aufnahme' : 'projekt', pegelDb: rund(gewinn), lufs: rund(laut), spitzeDbtp: rund(spitze) };
      // Tick 0 bis Ende: `sekundenJeTakt` gilt für 3840 Ticks, auch dort, wo ein Stück in doppelter Zeit geschrieben ist.
      fs.writeFileSync(verzeichnis, `${JSON.stringify({ schema: 'hades-webseite-ton', bitrateKbit: BITRATE, zielLufs: ZIEL_LUFS, stuecke: Object.fromEntries(alle.filter((x) => bisher[x.kennung]).map((x) => [x.kennung, bisher[x.kennung]])) }, null, 1)}\n`);
      console.log(`${s.titel}: ${rund(datei.length / 1e6)} MB, Kopf ${kopf.kopfBytes} Bytes vorn, ${kopf.rahmen} Rahmen, Vorlauf ${vorlauf} Proben, Rest in den ersten 1024 Proben ${anfang} dB, dekodiert ${gehoert[0].length} von ${frames} Proben, Element sagt ${rund(mitschnitt.dauer, 4)} s`);
      console.log(`  ${JSON.stringify(bisher[s.kennung])}\n  WAV ${rund(lufs(original))} LUFS, ${rund(spitzeDbtp(original))} dBTP, letzte Millisekunde ${rund(20 * Math.log10(Math.max(ende, 1e-9)), 1)} dBFS\n${spruenge.map((x) => `  Sprung ${JSON.stringify(x)}`).join('\n')}`);
    }
  } finally {
    await engine?.schliesse(); await browser?.schliesse();
    if (!behalten) for (let i = 0; i < 10; i += 1) { try { fs.rmSync(ARBEIT, { recursive: true, force: true }); break; } catch { await warte(300); } }
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) lauf().then(() => process.exit(0), (fehler) => { console.error(`FEHLER ${fehler.stack ?? fehler}`); process.exit(1); });
