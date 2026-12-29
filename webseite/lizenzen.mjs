// Erhebt die Lizenztexte aller Kisten, die in `kern.wasm` stecken, und schreibt sie nach `webseite/lizenztexte.json`.
//   node webseite/lizenzen.mjs     nach jeder Änderung an webseite/kern/Cargo.toml oder Cargo.lock
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HIER = path.dirname(fileURLToPath(import.meta.url)), cargo = path.join(os.homedir(), '.cargo', 'bin', process.platform === 'win32' ? 'cargo.exe' : 'cargo');
const wie = { cwd: path.join(HIER, 'kern'), maxBuffer: 1 << 26 };
const d = JSON.parse(execFileSync(cargo, ['metadata', '--format-version', '1', '--filter-platform', 'wasm32-unknown-unknown', '--offline'], wie));
const glatt = (p) => fs.readFileSync(p, 'utf8').replace(/\r\n/g, '\n').trim();
const liste = d.packages.filter((p) => p.source).map((p) => {
  const ort = path.dirname(p.manifest_path), datei = fs.readdirSync(ort).find((f) => /^LICENSE-MIT/i.test(f));
  if (!datei) throw new Error(`${p.name}: keine LICENSE-MIT, bitte ansehen (${p.license})`);
  return { name: p.name, version: p.version, lizenz: p.license, text: glatt(path.join(ort, datei)) };
});
// Die Standardbibliothek von Rust steckt ebenfalls darin; ihr Text liegt in der Werkzeugkette.
const kette = execFileSync(cargo.replace(/cargo(\.exe)?$/, 'rustc$1'), ['--print', 'sysroot'], wie).toString().trim(), version = execFileSync(cargo.replace(/cargo(\.exe)?$/, 'rustc$1'), ['--version'], wie).toString().trim().split(' ')[1];
liste.push({ name: '[[Rust-Standardbibliothek||Rust standard library]]', version, lizenz: 'MIT OR Apache-2.0', text: `Copyright (c) The Rust Project Contributors\n\n${glatt(path.join(kette, 'share', 'doc', 'rust', 'licenses', 'MIT.txt')).replace(/^[^]*?<copyright holders>\s*/i, '')}` });
// Zwei Teile bringt sie selbst mit, von anderen Urhebern: den Speicherverwalter und die Rechenfunktionen (Sinus, Logarithmus).
const quelle = path.join(kette, 'lib', 'rustlib', 'src', 'rust', 'library');
if (!fs.existsSync(quelle)) throw new Error('Der Quelltext der Standardbibliothek fehlt: „rustup component add rust-src“ rufen.');
const dl = fs.readdirSync(path.join(quelle, 'vendor')).find((n) => /^dlmalloc(-\d|$)/.test(n)), sperre = glatt(path.join(quelle, 'Cargo.lock')), fassung = (n) => new RegExp(`name = "${n}"\\nversion = "([^"]+)"`).exec(sperre)?.[1] ?? '';
liste.push({ name: 'dlmalloc', version: fassung('dlmalloc'), lizenz: 'MIT OR Apache-2.0', text: glatt(path.join(quelle, 'vendor', dl, 'LICENSE-MIT')) });
liste.push({ name: 'libm', version: '', lizenz: 'MIT', text: glatt(path.join(quelle, 'compiler-builtins', 'libm', 'LICENSE.txt')) });
liste.sort((a, b) => a.name.localeCompare(b.name));
fs.writeFileSync(path.join(HIER, 'lizenztexte.json'), `${JSON.stringify(liste, null, 1)}\n`);
console.log(liste.map((l) => `${l.name} ${l.version} (${l.lizenz})`).join('\n'));
