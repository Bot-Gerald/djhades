// Packt DJ HADES zum Herunterladen, für Windows, Mac und Linux. Nur Node, kein fremdes Paket; übersetzt wird hier nichts.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream, existsSync } from 'node:fs';
import { chmod, copyFile, link, lstat, mkdir, open, readFile, readdir, rename, rm, stat, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { pipeline } from 'node:stream/promises';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { crc32, createDeflateRaw } from 'node:zlib';

const HILFE = `Aufruf:
  node werkzeuge/paket.mjs programm --programme <Ordner> --ziel <Rust-Ziel> --aus <Ordner>   aus frisch gebauten Programmen
  node werkzeuge/paket.mjs programm --paket <Ordner> --aus <Ordner>                          aus einem fertigen Programmordner mit manifest.json, nur Windows
  node werkzeuge/paket.mjs klaenge --baenke <Ordner klangbaenke> --aus <Ordner>
  node werkzeuge/paket.mjs pruefen <entpackter Ordner „DJ HADES“>
Bei programm nach Bedarf:
  --baenke <Ordner klangbaenke oder Klangpaket>   packt neben der kleinen Fassung auch die mit allen Klängen
  --summe <SHA-256>                               die muss das Klangpaket haben
  --seite <Adresse>                               steht in READ ME - LIES MICH.txt
  --stamm <Quellbaum>                             sonst der Ordner über diesem Skript`;

export const OBERSTER = 'DJ HADES';
/** Genau diese neun gehen hinaus. Alle stehen unter CC0 1.0 oder sind selbst gerechnet. */
export const BAENKE = ['blech', 'chor-frei', 'geige', 'gitarre', 'klavier', 'orgel', 'schlagwerk', 'streicher', 'trompete'];
export const FREI = ['CC0 1.0', 'eigene Rechnung'];
/** Rust-Ziel, System und Name im Archiv. Die Namen tragen keine Fassungsnummer: Eine Adresse zeigt so immer auf das Neueste, und wer sie
 *  weitergegeben hat, verlässt sich darauf. */
export const ZIELE = {
  'x86_64-pc-windows-msvc': ['win32', 'windows'],
  'aarch64-apple-darwin': ['darwin', 'mac'], 'x86_64-apple-darwin': ['darwin', 'mac-intel'],
  'x86_64-unknown-linux-gnu': ['linux', 'linux'], 'aarch64-unknown-linux-gnu': ['linux', 'linux-arm'],
};
export const KLANGPAKET = 'DJ-HADES-Klangbaenke.zip';
/** Liegt dem Paket bei, steht aber nicht im Manifest. */
const BEIGELEGT = new Set(['READ ME - LIES MICH.txt', 'LICENSE', 'ins-menue.sh', 'dj-hades.desktop', 'dj-hades.png']);

const nein = (satz) => { throw new Error(satz); };
const ruf = (programm, args, ort) => execFileSync(programm, args, { cwd: ort, encoding: 'utf8', maxBuffer: 1 << 28 });
const ohneBom = (text) => text.replace(/^\uFEFF/, '');

export async function summe(pfad) {
  const h = createHash('sha256');
  for await (const stueck of createReadStream(pfad)) h.update(stueck);
  return h.digest('hex').toUpperCase(); // groß wie Get-FileHash
}
/** Ein Paketpfad ist relativ, hat Schrägstriche und keinen Umweg. */
export function relativ(p) {
  if (!p || /^\/|:|\\/.test(p) || p.split('/').some((t) => t === '' || t === '.' || t === '..')) nein(`Unsicherer Paketpfad: ${p}`);
  return p;
}
export async function* dateien(wurzel, vor = '') {
  for (const e of (await readdir(join(wurzel, vor), { withFileTypes: true })).sort((a, b) => (a.name < b.name ? -1 : 1))) {
    const rel = vor ? `${vor}/${e.name}` : e.name;
    if (e.isSymbolicLink()) nein(`Verweis im Paket: ${rel}`);
    if (e.isDirectory()) yield* dateien(wurzel, rel);
    else if (e.isFile()) yield rel;
    else nein(`Weder Datei noch Ordner: ${rel}`);
  }
}
async function lege(quelle, wurzel, rel) {
  const ziel = join(wurzel, relativ(rel));
  if ((await lstat(quelle)).isSymbolicLink()) nein(`Verweis als Quelle: ${quelle}`);
  await mkdir(dirname(ziel), { recursive: true });
  await copyFile(quelle, ziel);
  return { path: rel, sha256: await summe(ziel) };
}
async function zahl(pfad, muster, was) {
  const m = muster.exec(await readFile(pfad, 'utf8')) ?? nein(`${was} nicht gefunden in ${pfad}`);
  return m[1];
}

// ── Kein Benutzerpfad ───────────────────────────────────────────────────────────────────────────────────────────────

const NIEMAND = new Set(['runner', 'runneradmin', 'public']);
const NAME = String.raw`(?!\xE2\x80|\.)([\w\x80-\xff][\w\x80-\xff .-]{0,40}?)`;
const ORTE = String.raw`(?:[a-z]:[\\/]{1,4}users[\\/]{1,4}|(?<![\w.])/(?:users|home)/)`;
// In einem Programm stehen Texte ohne Trennung hintereinander. Dort zählt ein Name nur, wenn danach der Pfad weitergeht.
const IM_TEXT = new RegExp(`${ORTE}${NAME}(?=[\\\\/"'\`<>|\\s,;:)]|$)`, 'gi');
const IM_PROGRAMM = new RegExp(`${ORTE}${NAME}[\\\\/]{1,4}[\\w.]`, 'gi');

/** `konto` ist der Benutzerordner dessen, der packt; er zählt in jeder Schreibweise. */
export function benutzerpfade(bytes, konto = homedir()) {
  const programm = bytes.subarray(0, 8192).includes(0);
  // Ein Zeichen je Byte. Ohne die Nullen liest sich auch der Text der Windows-Aufrufe (UTF-16).
  const text = programm ? bytes.toString('latin1').replaceAll('\0', '') : bytes.toString('latin1');
  const funde = [...text.matchAll(programm ? IM_PROGRAMM : IM_TEXT)].filter((m) => !NIEMAND.has(m[1].toLowerCase())).map((m) => m[0]);
  const eigen = Buffer.from(konto.replace(/[\\/]+$/, '')).toString('latin1');
  if (eigen.length > 3 && !NIEMAND.has(basename(konto).toLowerCase())) {
    const klein = text.toLowerCase();
    for (const form of new Set([eigen, eigen.replaceAll('\\', '/'), eigen.replaceAll('\\', '\\\\')])) if (klein.includes(form.toLowerCase())) funde.push(form);
  }
  return [...new Set(funde)].map((f) => Buffer.from(f, 'latin1').toString('utf8'));
}
async function ohneBenutzerpfad(wurzel) {
  const STUECK = 1 << 24, RAND = 1024; const rot = [];
  for await (const rel of dateien(wurzel)) {
    const griff = await open(join(wurzel, rel)); const puffer = Buffer.allocUnsafe(STUECK + RAND);
    try {
      for (let ab = 0; ; ab += STUECK) {
        const { bytesRead } = await griff.read(puffer, 0, puffer.length, ab);
        for (const f of benutzerpfade(puffer.subarray(0, bytesRead))) rot.push(`${rel}: ${f}`);
        if (bytesRead < puffer.length) break;
      }
    } finally { await griff.close(); }
  }
  if (rot.length) nein(`Benutzerpfad im Paket:\n${rot.slice(0, 20).join('\n')}`);
}

// ── Programm: Manifest und Lizenzen ─────────────────────────────────────────────────────────────────────────────────

/** Vergleicht einen Ordner mit seinem manifest.json, in beide Richtungen. Bänke neben dem Programm prüft er mit. */
export async function pruefen(paket) {
  const m = JSON.parse(ohneBom(await readFile(join(paket, 'manifest.json'), 'utf8')));
  if (m.manifestVersion !== 1 || !/^[0-9a-f]{40}$/.test(m.sourceCommit) || !(m.protocolVersion >= 1) || !(m.projectSchemaVersion >= 1)) nein('Das Manifest ist unvollständig.');
  const soll = new Map();
  for (const f of [m.engine, ...m.ui, ...m.dateien]) {
    if (soll.has(relativ(f.path))) nein(`Doppelter Pfad: ${f.path}`);
    if (!/^[0-9A-F]{64}$/i.test(f.sha256)) nein(`Keine Prüfsumme: ${f.path}`);
    soll.set(f.path, f.sha256.toUpperCase());
  }
  for (const rel of ['ui/index.html', m.mcp.path, 'lizenzen/LIZENZEN.md', 'lizenzen/UEBERSICHT.md']) if (!soll.has(rel)) nein(`Fehlt im Manifest: ${rel}`);
  const da = new Set(); const baenke = existsSync(join(paket, 'klangbaenke'));
  for await (const rel of dateien(paket)) {
    if (rel === 'manifest.json' || BEIGELEGT.has(rel) || (baenke && rel.startsWith('klangbaenke/'))) continue;
    if (!soll.has(rel)) nein(`Datei steht nicht im Manifest: ${rel}`);
    if (await summe(join(paket, rel)) !== soll.get(rel)) nein(`Datei weicht vom Manifest ab: ${rel}`);
    da.add(rel);
  }
  for (const rel of soll.keys()) if (!da.has(rel)) nein(`Datei fehlt: ${rel}`);
  if (baenke) await bankordnerPruefen(join(paket, 'klangbaenke'));
  return { commit: m.sourceCommit, dateien: da.size, klangbaenke: baenke };
}

function quellenSauber(stamm, commit) {
  if (ruf('git', ['rev-parse', 'HEAD'], stamm).trim() !== commit) nein('Der Commit hat sich während des Packens geändert.');
  const offen = ruf('git', ['status', '--porcelain', '--', 'engine', 'ui', 'Cargo.toml', 'Cargo.lock'], stamm).trim();
  if (offen) nein(`Quellen sind nicht festgeschrieben:\n${offen}`);
}

async function lizenzen(stamm, paket, ziel) {
  const cache = join(process.env.CARGO_HOME ?? join(homedir(), '.cargo'), 'registry', 'src');
  const wurzeln = (await readdir(cache)).map((n) => join(cache, n));
  const ordner = (n, v) => wurzeln.map((w) => join(w, `${n}-${v}`)).find(existsSync) ?? nein(`Kiste fehlt im Cache: ${n} ${v}`);
  const baum = new Map();
  const zeilen = ruf('cargo', ['tree', '--locked', '--manifest-path', join('engine', 'Cargo.toml'), '-e', 'normal,build', '--target', ziel, '--prefix', 'none'], stamm);
  for (const z of zeilen.split(/\r?\n/)) {
    const m = /^([A-Za-z0-9_.+-]+) v(\d\S*)/.exec(z);
    if (m && m[1] !== 'hades-engine') baum.set(`${m[1]} ${m[2]}`, m.slice(1, 3));
  }
  if (baum.size < 2) nein('Der Abhängigkeitsbaum ist leer.');
  const nachtragOrt = join(stamm, 'docs', 'lizenztexte');
  const inventar = JSON.parse(ohneBom(await readFile(join(nachtragOrt, 'inventar.json'), 'utf8')));
  if (inventar.schema !== 'hades-license-supplement-1') nein('Unbekannter Lizenznachtrag.');
  const nachtrag = new Map(inventar.packages.map((e) => [`${e.name} ${e.version}`, e]));
  const eintraege = []; const tabelle = []; const gedeckt = new Set(); const offeneFragen = [];
  let textdateien = 0; let mpl = 0;

  const fremd = [];
  for (const t of inventar.linked ?? []) {
    if (t.via) {
      const k = `${t.via.crate} ${t.via.version}`;
      if (!baum.has(k)) {
        if ([...baum.values()].some(([n]) => n === t.via.crate)) nein(`Fremdteil ${t.name} gehört zu ${k}, gebaut wird eine andere Fassung.`);
        continue; // auf diesem System nicht dabei, etwa der WebView2-Lader auf dem Mac
      }
      if (await summe(join(ordner(t.via.crate, t.via.version), t.via.library)) !== t.via.librarySha256.toUpperCase()) nein(`Andere Bibliothek als eingetragen: ${t.name}`);
      if (t.via.versionFile) gedeckt.add(k);
    }
    for (const f of t.files) {
      const e = await lege(join(nachtragOrt, relativ(f.path)), paket, `lizenzen/lizenztexte/${f.path}`);
      if (e.sha256 !== f.sha256.toUpperCase()) nein(`Text des Fremdteils verändert: ${f.path}`);
      eintraege.push(e);
    }
    fremd.push(`${t.name} ${t.version}`);
  }

  for (const [k, [n, v]] of [...baum].sort(([a], [b]) => (a < b ? -1 : 1))) {
    const o = ordner(n, v);
    const toml = await readFile(join(o, 'Cargo.toml'), 'utf8');
    let lizenz = /^license\s*=\s*"([^"]+)"/m.exec(toml)?.[1] ?? '';
    if (/(^|[^A-Za-z-])A?GPL-/i.test(lizenz)) nein(`Copyleft im Baum: ${k} ${lizenz}`);
    if (/(^|[^A-Za-z])MPL-2\.0/.test(lizenz)) mpl++;
    if (!gedeckt.has(k)) for await (const d of dateien(o)) if (/\.(lib|a|dll|o|obj|so|dylib)$/i.test(d)) nein(`Kiste mit fertiger Bibliothek ohne Eintrag unter "linked": ${k} (${d})`);
    const texte = [];
    for (const d of (await readdir(o, { withFileTypes: true })).filter((d) => d.isFile() && /^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE)/i.test(d.name))) {
      eintraege.push(await lege(join(o, d.name), paket, `lizenzen/pakete/${n}-${v}/${d.name}`)); texte.push(d.name);
    }
    if (!texte.length) {
      const e = nachtrag.get(k) ?? nein(`Weder Lizenztext noch Nachtrag: ${k}`);
      if (await summe(join(o, 'Cargo.toml')) !== e.crateCargoSha256.toUpperCase() || !e.files.length) nein(`Nachtrag passt nicht zur Kiste: ${k}`);
      if (/UNRESOLVED/.test(e.licenseScope ?? '')) offeneFragen.push(k);
      for (const f of e.files) {
        const x = await lege(join(nachtragOrt, relativ(f.path)), paket, `lizenzen/${f.path}`);
        if (x.sha256 !== f.sha256.toUpperCase()) nein(`Nachtrag verändert: ${f.path}`);
        eintraege.push(x); texte.push(f.name);
      }
      lizenz += '; gewählt: MIT; Nachtrag';
    }
    textdateien += texte.length;
    tabelle.push(`| \`${n}\` | ${v} | ${lizenz} | ${texte.join(', ')} | <https://crates.io/crates/${n}/${v}> |`);
  }

  // Die Standardbibliothek steckt fest im Programm; ihre Texte liegen in der Werkzeugkette (Teil "rustc").
  const rust = ruf('rustc', ['--version'], stamm).trim();
  const doku = join(ruf('rustc', ['--print', 'sysroot'], stamm).trim(), 'share', 'doc', 'rust');
  for (const rel of ['COPYRIGHT-library.html', 'licenses/MIT.txt', 'licenses/Apache-2.0.txt', 'licenses/LLVM-exception.txt', 'licenses/Unicode-3.0.txt', 'licenses/BSD-2-Clause.txt'])
    eintraege.push(await lege(join(doku, rel), paket, `lizenzen/rust-standardbibliothek/${rel}`));
  eintraege.push(await lege(join(stamm, 'docs', 'LIZENZEN.md'), paket, 'lizenzen/LIZENZEN.md'));
  const englisch = join(stamm, 'docs', 'LICENSES.md'); // die englische Fassung, wo es sie gibt
  if (existsSync(englisch)) eintraege.push(await lege(englisch, paket, 'lizenzen/LICENSES.md'));
  eintraege.push(await lege(join(nachtragOrt, 'inventar.json'), paket, 'lizenzen/PRIMAER-NACHTRAG.json'));
  const uebersicht = join(paket, 'lizenzen', 'UEBERSICHT.md');
  await writeFile(uebersicht, [
    '# Lizenztexte dieses Pakets', '', `Ziel: \`${ziel}\`. Aufgeführt ist, was dieses Programm wirklich enthält, dazu die Kisten, die nur beim Bauen laufen.`, '',
    `Fest eingebunden, aber in keinem Lockfile: ${[...fremd, `Rust-Standardbibliothek (${rust})`].join(', ')}.`, '',
    `Die ${mpl} Kisten unter MPL-2.0 sind unverändert; ihren Quelltext gibt es unter der Adresse in der letzten Spalte.`, '',
    `In English: these are the license texts of everything this program contains. The ${mpl} crates under MPL-2.0 are unmodified; the last column says where to get their source code.`, '',
    '| Kiste | Fassung | Lizenz | Texte | Quelltext |', '|---|---|---|---|---|', ...tabelle, ''].join('\n'));
  eintraege.push({ path: 'lizenzen/UEBERSICHT.md', sha256: await summe(uebersicht) });
  return { eintraege, offeneFragen, angaben: {
    projekt: 'lizenzen/LIZENZEN.md', uebersicht: 'lizenzen/UEBERSICHT.md', texte: 'lizenzen/pakete', ziel,
    pakete: baum.size, textdateien, ohneText: [], mplPakete: mpl, fremdteile: fremd, standardbibliothek: rust } };
}

/** Aus frisch gebauten Programmen: Oberfläche, Lizenzen und Manifest dazulegen. */
async function versiegeln(stamm, programmordner, ziel, system, paket) {
  const commit = ruf('git', ['rev-parse', 'HEAD'], stamm).trim(); quellenSauber(stamm, commit);
  const endung = system === 'win32' ? '.exe' : ''; const programme = [];
  for (const [quelle, name] of [[`hades-engine${endung}`, system === 'win32' ? 'DJ HADES.exe' : 'hades-engine'], [`hades-mcp${endung}`, `hades-mcp${endung}`]]) {
    programme.push(await lege(join(programmordner, quelle), paket, name));
    if (system !== 'win32') await chmod(join(paket, name), 0o755);
  }
  const ui = [];
  for (const rel of ruf('git', ['-c', 'core.quotepath=false', 'ls-files', '--', 'ui'], stamm).trim().split(/\r?\n/)) ui.push(await lege(join(stamm, rel), paket, rel));
  const liz = await lizenzen(stamm, paket, ziel);
  const q = (p) => join(stamm, ...p.split('/'));
  const schnitt = Number(await zahl(q('ui/js/schnitt-modell.js'), /export function schreiben\(m\)[\s\S]*?\bv:\s*(\d+)/, 'Schnittfassung'));
  await writeFile(join(paket, 'manifest.json'), JSON.stringify({
    manifestVersion: 1, engineVersion: await zahl(q('engine/Cargo.toml'), /^version\s*=\s*"([^"]+)"/m, 'Fassung'),
    sourceCommit: commit, createdUtc: new Date().toISOString(), buildProfile: 'release', ziel,
    protocolVersion: Number(await zahl(q('engine/src/server/protocol.rs'), /pub const PROTOCOL_VERSION:\s*u32\s*=\s*(\d+)/, 'Protokollfassung')),
    projectSchemaVersion: schnitt, projectSchema: 'schnitt',
    schema: { name: await zahl(q('engine/src/projekt/mod.rs'), /pub const SCHEMA:\s*&str\s*=\s*"([^"]+)"/, 'Schemaname'),
      version: Number(await zahl(q('engine/src/projekt/mod.rs'), /pub const SCHEMA_VERSION:\s*u32\s*=\s*(\d+)/, 'Schemafassung')),
      quelle: 'engine/src/projekt/mod.rs', schnittAnsicht: schnitt },
    lizenzen: liz.angaben,
    engine: programme[0], mcp: { path: programme[1].path, start: 'Kindprozess eines MCP-Clients (docs/AGENT.de.md)' },
    ui, dateien: [programme[1], ...liz.eintraege],
  }, null, 2));
  quellenSauber(stamm, commit);
  if (liz.offeneFragen.length) console.warn(`Achtung: Lizenzumfang im Nachtrag als ungeklärt vermerkt: ${liz.offeneFragen.join(', ')}`);
}

/** Das größte Bild einer .ico-Datei, wenn es als PNG darin liegt. */
export function pngAusIco(ico) {
  let groesstes = null;
  for (let i = 0; i < ico.readUInt16LE(4); i++) {
    const o = 6 + 16 * i, breite = ico[o] || 256, bild = ico.subarray(ico.readUInt32LE(o + 12), ico.readUInt32LE(o + 12) + ico.readUInt32LE(o + 8));
    if (bild.subarray(1, 4).toString('latin1') === 'PNG' && (!groesstes || breite > groesstes.breite)) groesstes = { breite, bild };
  }
  return groesstes?.bild ?? nein('Im Symbol liegt kein PNG.');
}

/** READ ME - LIES MICH.txt für das Paket: mit Adresse, unter Windows mit dessen Zeilenenden. */
export function liesMich(vorlage, seite, system) {
  const text = (seite ? vorlage.replaceAll('{{SEITE}}', seite) : vorlage).replaceAll('\r\n', '\n');
  return system === 'win32' ? text.replaceAll('\n', '\r\n') : text;
}

/** Die kleine Fassung und, wenn Bänke genannt sind, aus demselben Ordner die mit allem darin. */
export async function programm(o) {
  const stamm = resolve(o.stamm ?? join(dirname(fileURLToPath(import.meta.url)), '..'));
  if (!o.aus || !(o.paket || (o.programme && o.ziel))) nein('Nötig sind --aus und entweder --paket oder --programme mit --ziel.');
  const [system, kurz] = ZIELE[o.paket ? 'x86_64-pc-windows-msvc' : o.ziel] ?? nein(`Unbekanntes Ziel: ${o.ziel}`);
  const endung = system === 'win32' ? 'zip' : 'tar.gz';
  const klein = async (paket) => {
    if (o.paket) for await (const rel of dateien(resolve(o.paket))) await lege(join(resolve(o.paket), rel), paket, rel);
    else await versiegeln(stamm, resolve(o.programme), o.ziel, system, paket);
    const vorlagen = join(stamm, 'verteilung');
    await writeFile(join(paket, 'READ ME - LIES MICH.txt'), liesMich(await readFile(join(vorlagen, 'READ ME - LIES MICH.txt'), 'utf8'), o.seite, system));
    if (!o.seite) console.warn('Achtung: Ohne --seite steht in READ ME - LIES MICH.txt noch der Platzhalter {{SEITE}}.');
    if (existsSync(join(stamm, 'LICENSE'))) await lege(join(stamm, 'LICENSE'), paket, 'LICENSE');
    else console.warn('Achtung: Im Quellbaum liegt keine LICENSE. Ohne sie darf niemand das Programm weitergeben.');
    if (system === 'linux') {
      for (const name of ['ins-menue.sh', 'dj-hades.desktop']) await lege(join(vorlagen, 'linux', name), paket, name);
      await chmod(join(paket, 'ins-menue.sh'), 0o755);
      await writeFile(join(paket, 'dj-hades.png'), pngAusIco(await readFile(join(stamm, 'ui', 'bild', 'hades.ico'))));
    }
    if (existsSync(join(paket, 'klangbaenke'))) nein('In der kleinen Fassung liegen Klangbänke.');
    return pruefen(paket);
  };
  const alles = async (paket) => {
    if (o.summe && await summe(o.baenke) !== o.summe.toUpperCase()) nein(`Das ist nicht das erwartete Klangpaket: ${o.baenke}`);
    // Das Klangpaket hat denselben obersten Ordner: An diesem Ort ausgepackt, liegen die Bänke neben dem Programm.
    if (o.baenke.endsWith('.zip')) auspacken(resolve(o.baenke), dirname(paket)); else await legeBaenke(o.baenke, paket);
    return pruefen(paket);
  };
  return packen(resolve(o.aus), [[`DJ-HADES-${kurz}-klein.${endung}`, klein], ...(o.baenke ? [[`DJ-HADES-${kurz}.${endung}`, alles]] : [])]);
}

// ── Klangbänke ──────────────────────────────────────────────────────────────────────────────────────────────────────

/** Die Liste muss genau die neun Namen tragen. */
export function bankliste(liste) {
  if (liste.some((n) => n.toLowerCase() === 'chor')) nein('Der Ordner chor gehört nicht ins Paket; der freie Chor heißt chor-frei.');
  if ([...liste].sort().join() !== BAENKE.join()) nein(`Die Bankliste ist nicht die der neun freien Bänke: ${liste.join(', ')}`);
  return liste;
}
/** Warum eine bank.json nicht hinaus darf, sonst `null`. */
export function bankMangel(roh) {
  try {
    const b = JSON.parse(ohneBom(roh)), name = b?.lizenz?.name;
    if (!FREI.includes(name)) return `Lizenz ${name ? `„${name}“ ist keine freie` : 'fehlt'}`;
    return /^[\w.-]+$/.test(b.datei ?? '') && /^[0-9a-f]{64}$/i.test(b.sha256 ?? '') ? null : 'Klangdatei oder Prüfsumme fehlt';
  } catch (e) { return `bank.json ist nicht lesbar: ${e.message}`; }
}
/** Prüft eine Bank und nennt ihre Dateien: bank.json, der Klang und die Lizenztexte, sonst nichts. */
async function bankPruefen(ort) {
  const name = basename(ort); if (!existsSync(join(ort, 'bank.json'))) nein(`Klangbank fehlt: ${name}`);
  const roh = await readFile(join(ort, 'bank.json'), 'utf8'), mangel = bankMangel(roh);
  if (mangel) nein(`Klangbank ${name}: ${mangel}`);
  const { datei, sha256 } = JSON.parse(ohneBom(roh)); const liste = [];
  for await (const rel of dateien(ort)) {
    if (rel !== 'bank.json' && rel !== datei && !/^[^/]+\.txt$/.test(rel)) nein(`Unerwartete Datei in der Klangbank ${name}: ${rel}`);
    liste.push(rel);
  }
  if (!liste.includes('LIZENZ.txt') || !(await stat(join(ort, 'LIZENZ.txt'))).size) nein(`Klangbank ${name}: LIZENZ.txt fehlt`);
  if (!liste.includes(datei) || await summe(join(ort, datei)) !== sha256.toUpperCase()) nein(`Klangbank ${name}: Der Klang passt nicht zu seiner Prüfsumme`);
  return liste;
}
async function bankordnerPruefen(ordner) {
  bankliste((await readdir(ordner)).sort());
  for (const b of BAENKE) await bankPruefen(join(ordner, b));
}

/** Legt die neun Bänke in ein Paket, jede geprüft. */
async function legeBaenke(ordner, paket) {
  for (const bank of bankliste(BAENKE)) for (const rel of await bankPruefen(join(resolve(ordner), bank))) {
    const quelle = join(resolve(ordner), bank, rel), ziel = join(paket, 'klangbaenke', bank, rel);
    await mkdir(dirname(ziel), { recursive: true });
    await link(quelle, ziel).catch(() => copyFile(quelle, ziel)); // ein zweiter Name statt einer Kopie: Die Bänke wiegen 860 MB
  }
}

/** Das Klangpaket trägt immer dieselbe Zeit: Aus denselben Bänken wird dieselbe Datei, und ihre Prüfsumme darf im Ablauf stehen. */
export async function klaenge(o) {
  if (!o.aus || !o.baenke) nein('Nötig sind --baenke und --aus.');
  return packen(resolve(o.aus), [[KLANGPAKET, async (paket) => {
    await legeBaenke(o.baenke, paket);
    await bankordnerPruefen(join(paket, 'klangbaenke'));
    return { klangbaenke: BAENKE.length };
  }]], new Date(Date.UTC(2026, 0, 1)));
}

// ── Archiv ──────────────────────────────────────────────────────────────────────────────────────────────────────────

/**
 * Schreibt ein ZIP: Namen sortiert und in UTF-8, jede Datei mit derselben Zeit. Gleicher Inhalt zur gleichen Zeit ist damit Byte für Byte
 * dieselbe Datei.
 */
async function zip(wurzel, ziel, zeit) {
  const aus = await open(ziel, 'wx'), verzeichnis = []; let stelle = 0;
  const schreibe = async (b, ab) => { for (let n = 0; n < b.length;) n += (await aus.write(b, n, b.length - n, ab + n)).bytesWritten; };
  const zahlen = (breite, ...w) => { const b = Buffer.alloc(breite * w.length); w.forEach((z, i) => (breite === 2 ? b.writeUInt16LE(z, 2 * i) : b.writeUInt32LE(z, 4 * i))); return b; };
  const uhr = (zeit.getUTCHours() << 11) | (zeit.getUTCMinutes() << 5) | (zeit.getUTCSeconds() >> 1);
  const tag = ((zeit.getUTCFullYear() - 1980) << 9) | ((zeit.getUTCMonth() + 1) << 5) | zeit.getUTCDate();
  try {
    for await (const rel of dateien(wurzel)) {
      const name = Buffer.from(rel), beginn = stelle, daten = beginn + 30 + name.length; let crc = 0, roh = 0;
      stelle = daten;
      await pipeline(createReadStream(join(wurzel, rel)), async function* (quelle) { for await (const s of quelle) { crc = crc32(s, crc); roh += s.length; yield s; } },
        createDeflateRaw(), async (quelle) => { for await (const s of quelle) { await schreibe(s, stelle); stelle += s.length; } });
      // Der Kopf vor den Daten und der Eintrag im Verzeichnis haben diese Felder gemeinsam. 0x800 heißt: Der Name steht in UTF-8.
      const felder = Buffer.concat([zahlen(2, 20, 0x800, 8, uhr, tag), zahlen(4, crc, stelle - daten, roh), zahlen(2, name.length, 0)]);
      await schreibe(Buffer.concat([zahlen(4, 0x04034b50), felder, name]), beginn);
      // Herkunft Unix (3), gewöhnliche Datei mit 0644. Mit Herkunft DOS deutet `unzip` unter Ubuntu die Namen um, und aus Umlauten wird Salat.
      verzeichnis.push(Buffer.concat([zahlen(4, 0x02014b50), zahlen(2, 0x031e), felder, zahlen(2, 0, 0, 0), zahlen(4, 0x81a40000, beginn), name]));
    }
    const liste = Buffer.concat(verzeichnis), zahl = verzeichnis.length;
    await schreibe(Buffer.concat([liste, zahlen(4, 0x06054b50), zahlen(2, 0, 0, zahl, zahl), zahlen(4, liste.length, stelle), zahlen(2, 0)]), stelle);
  } finally { await aus.close(); }
}

// Windows bringt bsdtar mit; ein `tar` aus dem Suchpfad kann dort ein anderes sein, das kein ZIP liest.
const TAR = process.platform === 'win32' ? join(process.env.SystemRoot ?? 'C:/Windows', 'System32', 'tar.exe') : 'tar';
const still = (programm, args, ort, dazu) => execFileSync(programm, args, { cwd: ort, stdio: ['ignore', 'ignore', 'inherit'], env: { ...process.env, COPYFILE_DISABLE: '1', ...dazu } });
/** Im tar.gz steht sonst, wie der heißt, der gepackt hat. */
const ohneBesitzer = () => (/bsdtar/.test(ruf(TAR, ['--version'])) ? ['--uid', '0', '--gid', '0', '--numeric-owner'] : ['--owner=0', '--group=0', '--numeric-owner']);
/** Packt mit dem Programm aus, das der Empfänger auch hat, nie mit eigenem Code: Was nur wir lesen könnten, fiele sonst nicht auf. */
export const auspacken = (archiv, wohin) => (process.platform === 'linux' && archiv.endsWith('.zip') ? still('unzip', ['-q', archiv], wohin, { LC_ALL: 'C.UTF-8' }) : still(TAR, ['-xf', archiv], wohin));

/** Jede Datei mit ihrer Prüfsumme, auf Wunsch auch mit dem Ausführungsrecht. Der Mac legt „ö“ beim Auspacken in zwei Zeichen ab; verglichen wird eine Schreibweise. */
async function abdruck(wurzel, rechte) {
  const d = new Map();
  for await (const rel of dateien(wurzel)) d.set(rel.normalize('NFC'), `${await summe(join(wurzel, rel))} ${rechte ? (await stat(join(wurzel, rel))).mode & 0o111 : ''}`);
  return d;
}

/** Füllt einen Arbeitsordner in Stufen und packt ihn nach jeder unter ihrem Namen ein. Jedes Archiv packt er wieder aus und vergleicht es
 *  Datei für Datei; erst wenn alle stimmen, liegen sie mit ihren Summen in `aus`. */
export async function packen(aus, stufen, zeit = new Date()) {
  for (const [datei] of stufen) if (existsSync(join(aus, datei))) nein(`Das Archiv gibt es schon: ${join(aus, datei)}`);
  const arbeit = join(aus, `.packen-${process.pid}`), hin = join(arbeit, 'hin'), her = join(arbeit, 'her'), fertig = [];
  await mkdir(join(hin, OBERSTER), { recursive: true });
  try {
    for (const [datei, fuellen] of stufen) {
      const angaben = await fuellen(join(hin, OBERSTER)), alsZip = datei.endsWith('.zip');
      await ohneBenutzerpfad(hin);
      if (alsZip) await zip(hin, join(arbeit, datei), zeit);
      else still(TAR, [...ohneBesitzer(), '-czf', `../${datei}`, OBERSTER], hin);
      await rm(her, { recursive: true, force: true }); await mkdir(her);
      auspacken(`../${datei}`, her);
      const rechte = !alsZip && process.platform !== 'win32', soll = await abdruck(hin, rechte), ist = await abdruck(her, rechte);
      for (const [rel, wert] of soll) if (ist.get(rel) !== wert) nein(`Nach dem Auspacken anders: ${rel}`);
      if (ist.size !== soll.size) nein('Nach dem Auspacken liegen mehr Dateien da.');
      fertig.push({ ...angaben, archiv: join(aus, datei), bytes: (await stat(join(arbeit, datei))).size, dateien: soll.size });
    }
    for (const { archiv } of fertig) await rename(join(arbeit, basename(archiv)), archiv);
    await summenliste(aus);
    return fertig;
  } finally { await rm(arbeit, { recursive: true, force: true }); }
}
/** SHA256SUMS.txt über alle Archive im Ordner, in der Form, die `sha256sum -c` liest. */
async function summenliste(aus) {
  const zeilen = [];
  for (const n of (await readdir(aus)).filter((n) => /^DJ-HADES-.*\.(zip|tar\.gz|dmg)$/.test(n)).sort()) zeilen.push(`${(await summe(join(aus, n))).toLowerCase()}  ${n}\n`);
  await writeFile(join(aus, 'SHA256SUMS.txt'), zeilen.join(''));
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const [, , tat, ...rest] = process.argv; const o = {};
  for (let i = 0; i < rest.length; i += 2) if (/^--(paket|programme|ziel|aus|baenke|summe|seite|stamm)$/.test(rest[i]) && rest[i + 1]) o[rest[i].slice(2)] = rest[i + 1];
  try {
    const ergebnis = tat === 'programm' ? await programm(o) : tat === 'klaenge' ? await klaenge(o) : tat === 'pruefen' && rest[0] ? await pruefen(resolve(rest[0]))
      : nein(HILFE);
    console.log(JSON.stringify(ergebnis, null, 2));
  } catch (e) { console.error(`Abbruch: ${e.message}`); process.exitCode = 1; }
}
