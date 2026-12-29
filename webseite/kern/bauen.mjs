// Baut den Rechenkern für den Browser, mit niedrigster Stufe und wenigen Fäden, damit nebenbei ungestört Musik laufen kann.
//   node webseite/kern/bauen.mjs                 der Freigabebau
import { spawn } from 'node:child_process';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HIER = path.dirname(fileURLToPath(import.meta.url)), BAUM = path.resolve(HIER, '..', '..'), daheim = (n) => process.env[`${n}_HOME`] ?? path.join(os.homedir(), `.${n.toLowerCase()}`);
const cargo = path.join(daheim('CARGO'), 'bin', process.platform === 'win32' ? 'cargo.exe' : 'cargo');
const args = process.argv.length > 2 ? process.argv.slice(2) : ['build', '--release', '--target', 'wasm32-unknown-unknown'];
const kind = spawn(cargo, args, {
  cwd: HIER, stdio: 'inherit',
  env: { ...process.env, CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS ?? '3',
    CARGO_ENCODED_RUSTFLAGS: ['-Ctarget-feature=+simd128', ...[[BAUM, '/hades'], [daheim('CARGO'), '/cargo'], [daheim('RUSTUP'), '/rust']].map(([von, nach]) => `--remap-path-prefix=${von}=${nach}`)].join('\x1f') },
});
kind.on('error', (e) => { console.error(e.code === 'ENOENT' ? `Hier liegt kein cargo: ${cargo}` : e.message); process.exitCode = 1; });
kind.on('spawn', () => { try { os.setPriority(kind.pid, os.constants.priority.PRIORITY_LOW); } catch { /* dann eben mit gewöhnlicher Stufe */ } });
kind.on('exit', (code) => { process.exitCode = code ?? 1; });
