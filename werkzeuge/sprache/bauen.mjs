import { readFileSync, writeFileSync, readdirSync, existsSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ernte } from './ernte.mjs';

export const STAMM = join(fileURLToPath(new URL('.', import.meta.url)), '..', '..'), BUCH = join(STAMM, 'ui/sprache/en.json');
export const lies = () => (existsSync(BUCH) ? JSON.parse(readFileSync(BUCH, 'utf8')) : {});
export function schreibe(buch) {
  mkdirSync(join(STAMM, 'ui/sprache'), { recursive: true });
  writeFileSync(BUCH, `{\n${Object.keys(buch).sort((a, b) => (a < b ? -1 : 1)).map((k) => `${JSON.stringify(k)}: ${JSON.stringify(buch[k])}`).join(',\n')}\n}\n`);
}
if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const [, , a, b] = process.argv, buch = lies();
  if (a && !a.startsWith('--')) {
    let neu = 0, gleich = 0;
    for (const n of readdirSync(join(a, 'teile')).filter((x) => existsSync(join(a, 'en', x)))) {
      const en = JSON.parse(readFileSync(join(a, 'en', n), 'utf8').replace(/^\uFEFF/, ''));
      for (const e of JSON.parse(readFileSync(join(a, 'teile', n), 'utf8'))) { const x = en[e.n]?.trim(); if (!x) continue; if (x === e.de) gleich += 1; if (buch[e.de] !== (x === e.de ? '' : x)) neu += 1; buch[e.de] = x === e.de ? '' : x; }
    }
    console.log(`${neu} neu oder geaendert, ${gleich} gleich lautend, zusammen ${Object.keys(buch).length}`);
  }
  if (a === '--setze') { const e = Object.entries(JSON.parse(readFileSync(b, 'utf8').replace(/^\uFEFF/, ''))); for (const [de, en] of e) buch[de] = en === de ? '' : en; console.log(`${e.length} gesetzt`); }
  const texte = ernte(), da = new Set(texte.flatMap((e) => [e.de, ...e.rand]));
  // Fassungen mit Leerraum am Rand folgen aus der ohne.
  // Ein klein geschriebenes Wort ohne Übersetzung ist meist eine Kennung („ersetzen“ als Name einer Tat): Daraus folgt nichts für „ ersetzen“ am Satzende.
  for (const e of texte) for (const r of e.rand) if (e.de in buch && (buch[e.de] || !/^[a-zäöüß]+$/.test(e.de))) buch[r] = r.match(/^\s*/)[0] + (buch[e.de] || e.de) + r.match(/\s*$/)[0];
  if (a && a !== '--offen') schreibe(buch);
  const fehlt = texte.filter((e) => !(e.de in buch)), zuviel = Object.keys(buch).filter((k) => !da.has(k));
  console.log(`Quelltext ${texte.length} Texte, ohne Uebersetzung ${fehlt.length}, im Woerterbuch ohne Fundstelle ${zuviel.length}`);
  for (const e of fehlt.slice(0, 12)) console.log('  fehlt:', e.de.slice(0, 110), e.wo[0]);
  if (a === '--offen') writeFileSync(b, JSON.stringify(fehlt.map((e, n) => ({ n, de: e.de, wo: e.wo.join(' ') })), null, 1));
}
