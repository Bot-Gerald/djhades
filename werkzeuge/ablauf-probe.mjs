// Was die Abläufe auf GitHub dürfen und welche Dateien sie und die Anleitung für Assistenten nennen.
//
//   node --test werkzeuge/ablauf-probe.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const lies = (p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');
const BAU = lies('.github/workflows/bau.yml'), HINAUS = lies('.github/workflows/veroeffentlichen.yml'), ANLEITUNG = lies('AGENTS.md');
const ENTWURF = HINAUS.slice(HINAUS.indexOf('\n  entwurf:\n'));
/** An diesen Namen hängen Adressen der Form `releases/latest/download/<Name>`, die andere weitergegeben haben. Sie ändern sich nie. */
const NAMEN = ['DJ-HADES-windows.zip', 'DJ-HADES-windows-klein.zip', 'DJ-HADES-mac.dmg', 'DJ-HADES-mac-klein.dmg', 'DJ-HADES-linux.tar.gz', 'DJ-HADES-linux-klein.tar.gz',
  'DJ-HADES-Klangbaenke.zip'].sort();
const genannt = (text) => [...new Set(text.match(/DJ-HADES-[\w-]+\.(?:tar\.gz|zip|dmg)/g))].sort();

test('das Veröffentlichen startet nur von Hand, legt nur einen Entwurf an und darf nur dabei schreiben', () => {
  assert.match(HINAUS, /\non:\n {2}workflow_dispatch:\n\n/);
  assert.match(HINAUS, /\npermissions:\n {2}contents: read\n/);
  assert.deepEqual(HINAUS.match(/^ *[\w-]+: write$/gm), ['      contents: write']);
  assert.match(ENTWURF, /\n {6}contents: write\n/);
  assert.match(ENTWURF, /gh release create .* --draft /); assert.doesNotMatch(HINAUS, /secrets\.|gh release edit|draft=false/);
  assert.doesNotMatch(ENTWURF, /actions\/checkout|werkzeuge\/|verteilung\//, 'mit Schreibrecht läuft nichts aus der Ablage');
});

test('jede Aktion ist auf einen Commit festgenagelt, und beide Abläufe bauen gleich', () => {
  const aktionen = (yml) => new Map([...yml.matchAll(/uses: (\S+)@(\S+)/g)].map((m) => [m[1], m[2]]));
  for (const [name, stand] of [...aktionen(BAU), ...aktionen(HINAUS)]) { assert.match(name, /^actions\/[\w-]+$/); assert.match(stand, /^[0-9a-f]{40}$/, name); }
  for (const [name, stand] of aktionen(HINAUS)) assert.equal(aktionen(BAU).get(name) ?? stand, stand, name);
  for (const zeile of [/RUST_FASSUNG: .*/, /MACOSX_DEPLOYMENT_TARGET: .*/, /cargo build .*/, /RUSTFLAGS=.*/]) assert.equal(zeile.exec(HINAUS)[0], zeile.exec(BAU)[0]);
  assert.ok(BAU.includes(JSON.stringify(/system: \[(.*)\]/.exec(HINAUS)[1].split(', '))), 'dieselben drei Läufer');
});

test('überall stehen die festen Namen, und niemand soll Geladenes ungeprüft ausführen', () => {
  assert.deepEqual(genannt(ENTWURF), NAMEN);
  for (const p of ['README.md', 'README.de.md']) {
    const laden = [...lies(p).matchAll(/releases\/latest\/download\/([^"\s)]+)/g)].map((m) => m[1]);
    assert.ok(laden.length && laden.every((n) => NAMEN.includes(n)), `${p}: ${laden.join(', ')}`);
  }
  assert.match(HINAUS, /\n {2}KLAENGE_SHA256: [0-9a-f]{64}\n/);
  assert.deepEqual(genannt(ANLEITUNG).filter((n) => !NAMEN.includes(n)), []);
  for (const n of ['DJ-HADES-windows.zip', 'DJ-HADES-mac.dmg', 'DJ-HADES-linux.tar.gz', 'SHA256SUMS.txt']) assert.ok(ANLEITUNG.includes(n), n);
  assert.ok(ANLEITUNG.trimEnd().split('\n').length <= 80, 'höchstens 80 Zeilen');
  assert.doesNotMatch(ANLEITUNG, /\|\s*(?:sh|bash|zsh|iex|Invoke-Expression)\b/);
});
