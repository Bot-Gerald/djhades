// Stimmt docs/INSIDE.md noch? Jeder Pfad, jeder Name und jede Probe, die dort steht, muss es im Quelltext geben: node --test werkzeuge/anleitung-probe.mjs
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const STAMM = join(dirname(fileURLToPath(import.meta.url)), '..');
const SEITEN = ['docs/INSIDE.md', 'docs/MAKE-IT-YOURS.md', 'docs/UMBAUEN.md'];
const lies = (f) => readFileSync(join(STAMM, f), 'utf8');
const alle = (ordner) => readdirSync(join(STAMM, ordner), { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? alle(`${ordner}/${e.name}`) : [`${ordner}/${e.name}`]));
const dateien = ['engine/src', 'ui', 'werkzeuge', 'verteilung', 'proben', '.github'].flatMap(alle);
const quelle = dateien.filter((f) => /\.(rs|js|mjs|css|html|yml|plist|sh)$/.test(f) && f !== 'werkzeuge/anleitung-probe.mjs').map(lies).join('\n') + lies('Cargo.toml') + lies('engine/build.rs');

/** Was in einfachen Backticks steht, ohne die Befehlskästen. */
const worte = (text) => [...text.replace(/^```[\s\S]*?^```/gm, '').matchAll(/`([^`\n]+)`/g)].map((m) => m[1]);
/** Gibt es diesen Pfad? `*` steht für einen Teil des Namens. */
function gibtEs(pfad) {
  if (!pfad.includes('*')) return existsSync(join(STAMM, pfad));
  const muster = new RegExp(`^${pfad.split('*').map((t) => t.replace(/[.+?^${}()|[\]\\]/g, '\\$&')).join('[^/]*')}$`);
  const ordner = pfad.slice(0, pfad.lastIndexOf('/', pfad.indexOf('*')));
  return existsSync(join(STAMM, ordner)) && alle(ordner).some((f) => muster.test(f));
}
const istPfad = (w) => /^(engine|ui|werkzeuge|verteilung|proben|docs|webseite|\.github)\/[\w./*-]*$/.test(w);
const istName = (w) => /^--[a-z][\w-]*[a-z0-9]$/.test(w) || /^[A-Za-z_]\w{3,}(\(\w*\))?$/.test(w);
const kennt = (w) => quelle.includes(w.replace(/\(.*$/, ''));

test('Jeder Pfad der Anleitung führt zu einer Datei', () => {
  const pfade = SEITEN.flatMap((s) => worte(lies(s)).filter(istPfad));
  assert.ok(pfade.length > 40, `nur ${pfade.length} Pfade gefunden`);
  // Diese zwei legt erst an, wer den Rezepten folgt.
  const neu = ['ui/css/eigene.css', 'ui/js/seq-hallo.js'];
  assert.deepEqual([...new Set(pfade.filter((p) => !neu.includes(p) && !gibtEs(p)))], []);
  assert.equal(gibtEs('ui/js/gibt-es-nicht.js'), false); assert.equal(gibtEs('ui/js/gibt-es-nicht-*.js'), false);
});

test('Jeder Name der Anleitung steht im Quelltext', () => {
  const namen = [...new Set(worte(lies('docs/INSIDE.md')).filter(istName))];
  assert.ok(namen.length > 90, `nur ${namen.length} Namen gefunden`);
  const nurHier = ['daten', 'extensions', 'lizenzen', 'main'];
  assert.deepEqual(namen.filter((n) => !kennt(n) && !nurHier.includes(n)), []);
  assert.equal(kennt('DIESEN_NAMEN_' + 'GIBT_ES_NICHT'), false);
});

test('Jede genannte Rust-Probe gibt es', () => {
  const text = lies('docs/INSIDE.md'), proben = [...text.matchAll(/cargo test (?:--bin [\w-]+ )?([a-z_]{6,}(?:::)?)/g)].map((m) => m[1]);
  assert.ok(proben.length >= 7, `nur ${proben.length} Proben gefunden`);
  const da = (p) => (p.endsWith('::') ? new RegExp(`mod ${p.slice(0, -2)}\\b`).test(quelle) : new RegExp(`fn \\w*${p}\\w*\\(`).test(quelle));
  assert.deepEqual(proben.filter((p) => !da(p)), []); assert.equal(da('diese_probe_gibt_es_nicht'), false);
});

test('Jeder Verweis der drei Seiten führt irgendwohin', () => {
  const kopf = (z) => z.replace(/^#+ /, '').toLowerCase().replace(/[^\p{L}\p{N} _-]/gu, '').trim().replace(/ /g, '-');
  for (const s of SEITEN) {
    const text = lies(s), ziele = [...text.matchAll(/\]\((?!https?:)([^)]+)\)|src="([^"]+)"/g)].map((m) => m[1] ?? m[2]);
    for (const z of ziele) {
      const [pfad, anker] = z.split('#'), datei = pfad ? join(dirname(s), pfad).replace(/\\/g, '/') : s;
      assert.ok(existsSync(join(STAMM, datei)), `${s}: ${z} fehlt`);
      if (anker && statSync(join(STAMM, datei)).isFile()) assert.ok(lies(datei).split('\n').filter((l) => /^#+ /.test(l)).some((l) => kopf(l) === anker), `${s}: ${z} hat keine solche Überschrift`);
    }
  }
});
