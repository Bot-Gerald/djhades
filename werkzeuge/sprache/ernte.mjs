// Sammelt die lesbaren Texte aus Oberflaeche, Engine und Startprojekten fuer das Woerterbuch.
// `{}` steht fuer etwas Eingesetztes (`${...}` in js, `{...}` in Rust). Zu viel schadet nicht: Das Woerterbuch gilt nur fuer Text, der auf den
// Schirm kommt (ui/js/sprache.js).
import { readFileSync, writeFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { texteInRust } from './rust-texte.mjs';

const STAMM = join(fileURLToPath(new URL('.', import.meta.url)), '..', '..');
const alle = (o, e) => readdirSync(o).flatMap((n) => { const p = join(o, n); return statSync(p).isDirectory() ? alle(p, e) : e.some((x) => n.endsWith(x)) ? [p] : []; });
const roh = (s) => { try { return JSON.parse(`"${s.replace(/\\(?:x([0-9a-fA-F]{2})|u\{([0-9a-fA-F]+)\}|0|\r?\n|([^"\\/bfnrtu]))/g, (m, x, u, c) => (x || u ? JSON.stringify(String.fromCodePoint(parseInt(x ?? u, 16))).slice(1, -1) : c ?? '')).replace(/(?<!\\)"/g, '\\"').replace(/\n/g, '\\n').replace(/\r/g, '').replace(/\t/g, '\\t')}"`); } catch { return s; } };

/** Zeichenketten und Vorlagen eines js-Quelltexts als [Stelle, Text]; Vorlagen mit `{}` je Einsatz, Verschachteltes auch fuer sich. */
export function texteInJs(s) {
  const aus = [], n = s.length; let i = 0;
  const REGEX_DAVOR = /(?:^|[(,=:[!&|?{};+\-*%<>~^\n]|\b(?:return|typeof|case|in|of|delete|void|throw|new|else|do|yield|await))\s*$/;
  const code = (ende) => { // liest Programmtext bis zur schliessenden Klammer einer Vorlage
    let tiefe = 0;
    while (i < n) {
      const c = s[i];
      if (c === '/' && s[i + 1] === '*') { const e = s.indexOf('*/', i + 2); i = e < 0 ? n : e + 2; continue; }
      if (c === '/' && s[i + 1] === '/') { const e = s.indexOf('\n', i); i = e < 0 ? n : e; continue; }
      if (c === "'" || c === '"') { const ab = i; i += 1; while (i < n && s[i] !== c && s[i] !== '\n') i += s[i] === '\\' ? 2 : 1; aus.push([ab, roh(s.slice(ab + 1, i))]); i += 1; continue; }
      if (c === '`') { vorlage(); continue; }
      if (c === '/' && REGEX_DAVOR.test(s.slice(Math.max(0, i - 40), i))) { let k = false; i += 1; while (i < n && s[i] !== '\n') { if (s[i] === '\\') { i += 2; continue; } if (s[i] === '[') k = true; else if (s[i] === ']') k = false; else if (s[i] === '/' && !k) break; i += 1; } i += 1; continue; }
      if (ende && c === '{') tiefe += 1;
      if (ende && c === '}') { if (!tiefe) { i += 1; return; } tiefe -= 1; }
      i += 1;
    }
  };
  const vorlage = () => {
    const ab = i; let t = ''; i += 1; let von = i;
    while (i < n && s[i] !== '`') {
      if (s[i] === '\\') { i += 2; continue; }
      if (s[i] === '$' && s[i + 1] === '{') { t += roh(s.slice(von, i)); i += 2; code(true); t += '{}'; von = i; continue; }
      i += 1;
    }
    aus.push([ab, t + roh(s.slice(von, i))]); i += 1;
  };
  code(false); return aus;
}

const DEUTSCH = /[ÄÖÜäöüß„“]|\b(?:der|die|das|den|dem|des|und|oder|nicht|kein\w*|ein\w{0,2}|mit|ist|sind|wird|auf|zu[mr]?|vo[rnm]|nach|bei|noch|alle\w?|ohne|bis|im|aus|an|ab|hier|jetzt|schon|nur|wie|was|wo|du|dein\w*|hat|kann)\b/;
const WORTLAUT = /(?:^|[ :(.„-])[A-ZÄÖÜ][a-zäöüß]{2,}|^[:,.;] ?[a-zäöü]|[äöüß]/, KENNUNG = /^[a-z-]+$|^[#.[<]|=|^[A-Z][a-z]+(?:[A-Z][a-z]*)+$|^Arrow|^Page(?:Up|Down)|\{ |\bvar\(|=>|Error$|^:scope|;.*;|^Content-Type$|^[\w./-]*\/[\w./-]*$|\|\|/;
/** Ein gewöhnliches Wort: „gleich wieder frei“ ist ein Satz, „button, summary, input“ eine Auswahl, „inline-flex“ ein Stilwert. */
const NAMEN = new Set('a audio auto block button canvas details dialog div fieldset flex form grid iframe img inherit inline input label li nav none normal ol option output p path polite section select span start strict summary svg table tbody td textarea th tr ul use video'.split(' '));
const SATZ = (worte) => worte.every((w) => /^[a-z]+$/.test(w)) && worte.some((w) => w.length > 2 && !NAMEN.has(w));
/** Kann das jemand lesen? Kennungen, Auswahlausdruecke, Pfade und Stilwerte nicht. */
export function lesbar(t) {
  const k = t.replace(/\{\}/g, ' ').trim();
  if (!/[A-Za-zÄÖÜäöüß]{2}/.test(k) || k.length > 900) return false;
  if (WORTLAUT.test(t) && !KENNUNG.test(t)) return true;                               // Smart-Kisten, Grund: {}, „: Vorgabe gesetzt“
  if (/^[a-z][\w$]*$/.test(k) && !/[äöüß]/.test(k)) return false;                     // einWort
  if (/^[\w.$-]*[-_./:][\w.$/:*-]*$/.test(k) && !/[äöüß]/i.test(k)) return false;      // ein-wort, pfad/teil, a.b
  if ((!t.startsWith('{}') || !DEUTSCH.test(k)) && /^[.#[@:*>]|^(?:var|rgba?|hsl|url|calc|translate|scale|rotate|matrix|cubic-bezier|drop-shadow|blur)\(|^(?:https?|ws|data|blob|file):|^--|^</.test(k)) return false;
  if (/^[A-Z][A-Za-z]*$/.test(k) && /[a-z][A-Z]/.test(k)) return false;                // KlasseName
  if (/^(?:[a-z-]+:\s*[^;]+;?\s*)+$/.test(k) && /[a-z]:/.test(k) && !DEUTSCH.test(k)) return false; // stil: wert
  if (/^[a-z-]+(?:[ ,>+~]+[.#]?[a-z-]+(?:\[[^\]]*\])?)+$/.test(k) && !DEUTSCH.test(k) && !SATZ(k.split(/[ ,>+~]+/))) return false; // auswahl ausdruck
  if (/[=;{}]|=>|\)\.|&&|\|\|/.test(k.replace(/\{\}/g, '')) && !DEUTSCH.test(k)) return false;
  if (/^[A-Z0-9_ ]+$/.test(k) && (k.includes('_') || k.length < 4)) return false;
  return true;
}

function ausHtml(s) {
  const aus = [], ohne = s.replace(/<!--[^]*?-->/g, (m) => ' '.repeat(m.length)).replace(/<(script|style)\b[^]*?<\/\1>/g, (m) => ' '.repeat(m.length));
  const ent = (t) => t.replace(/&nbsp;/g, '\u00a0').replace(/&amp;/g, '&').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&#(\d+);/g, (_, z) => String.fromCodePoint(+z)).replace(/\s+/g, ' ').trim();
  for (const m of ohne.matchAll(/>([^<>]+)</g)) if (m[1].trim()) aus.push([m.index + 1, ent(m[1])]);
  for (const m of ohne.matchAll(/\s(?:title|aria-label|aria-description|aria-valuetext|aria-roledescription|placeholder|alt|label|data-wort|data-name|data-ansage)="([^"]+)"/g)) aus.push([m.index, ent(m[1])]);
  return aus;
}

function ausRust(s) {
  const aus = [], test = s.search(/\n#\[cfg\(test\)\]\s*\n(?:pub(?:\([^)]*\))? )?mod \w+ \{/), bis = test < 0 ? s.length : test;
  for (const [a, b] of texteInRust(s)) {
    if (a > bis) break;
    const davor = s.slice(Math.max(0, a - 160), a);
    if (/(?:trace|debug|info|warn|error|panic|unreachable|assert\w*|debug_assert\w*|println|eprintln|todo)!\s*\((?:[^()"]|"(?:[^"\\]|\\.)*"|\([^()]*\))*$/.test(davor) || /\.expect\(\s*$|#\[(?:doc|error|cfg|serde|ignore|allow|expect|deprecated|must_use)[^\]]*$/.test(davor)) continue;
    aus.push([a, roh(s.slice(a + 1, b - 1).replace(/\\\r?\n\s*/g, '')).replace(/\{\{|\}\}/g, (m) => (m === '{{' ? '\u0001' : '\u0002')).replace(/\{[^{}]*\}/g, '{}').replace(/\u0001/g, '{').replace(/\u0002/g, '}')]);
  }
  return aus;
}

export function ernte(stamm = STAMM) {
  const texte = new Map(), zeile = (s, i) => s.slice(0, i).split('\n').length;
  const nimm = (pfad, s, funde, art, sieb = lesbar) => { for (const [i, t] of art === 'ui' ? funde.flatMap(([i, t]) => (/\S\s*\n\s*\S/.test(t) && !/\bvec[234]\b|\bgl_|\bprecision\b|[;{]\s*\n/.test(t) ? [[i, t], ...t.split('\n').map((z) => [i, z])] : [[i, t]])) : funde) { const mitRand = t.replace(/\s+/g, ' '), de = mitRand.trim(); if (!sieb(de)) continue; const e = texte.get(de) ?? { de, art: new Set(), wo: [], rand: new Set() }; e.art.add(art); if (mitRand !== de) e.rand.add(mitRand); if (e.wo.length < 3) e.wo.push(`${relative(stamm, pfad).replace(/\\/g, '/')}:${zeile(s, i)}`); texte.set(de, e); } };
  for (const p of alle(join(stamm, 'ui/js'), ['.js']).filter((x) => !x.endsWith('sprache.js'))) { const s = readFileSync(p, 'utf8'), funde = texteInJs(s); nimm(p, s, funde, 'ui'); nimm(p, s, funde, 'wort', (t) => /^[a-zäöüß]{2,22}$/.test(t)); }
  for (const p of alle(join(stamm, 'ui'), ['.html']).filter((x) => !/node_modules/.test(x))) { const s = readFileSync(p, 'utf8'); nimm(p, s, ausHtml(s), 'seite', (t) => /[A-Za-zÄÖÜäöüß]{2}/.test(t)); }
  for (const p of alle(join(stamm, 'ui/css'), ['.css']).filter((x) => !x.endsWith('sprache-en.css'))) { const s = readFileSync(p, 'utf8').replace(/\/\*[^]*?\*\//g, (m) => ' '.repeat(m.length)); nimm(p, s, [...s.matchAll(/content:\s*(["'])((?:(?!\1)[^\\]|\\.)*)\1/g)].map((m) => [m.index, m[2]]), 'stil', (t) => /[A-Za-zÄÖÜäöüß]{2}/.test(t)); }
  for (const p of alle(join(stamm, 'engine/src'), ['.rs']).filter((x) => !/hades-mcp|tests?\.rs$|[\\/]tests[\\/]|_probe|[\\/]referenz[\\/]/.test(x))) { const s = readFileSync(p, 'utf8'); nimm(p, s, ausRust(s), 'engine', (t) => lesbar(t) && (DEUTSCH.test(t) || /^[A-ZÄÖÜ][a-zäöüß]/.test(t) || /^DJ HADES [a-zäöüß]/.test(t))); }
  // Namen von Spuren und Mustern der Startprojekte: Fremde lesen sie als Erstes.
  for (const p of alle(join(stamm, 'ui/startprojekte'), ['.json']).filter((x) => !x.endsWith('verzeichnis.json'))) { const d = JSON.parse(readFileSync(p, 'utf8')); nimm(p, '', [...(d.tracks ?? []), ...(d.patterns ?? []), ...(d.arrangements ?? [])].map((x) => [0, x.name ?? '']), 'stueck', (t) => /[A-Za-zÄÖÜäöüß]{2}/.test(t)); }
  return [...texte.values()].map((e) => ({ de: e.de, art: [...e.art].sort().join('+'), wo: e.wo, rand: [...e.rand] }));
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const t = ernte(), z = {}; for (const e of t) { z[e.art] ??= [0, 0]; z[e.art][0] += 1; z[e.art][1] += e.de.length; }
  console.log(t.length, 'Texte', t.reduce((a, e) => a + e.de.length, 0), 'Zeichen'); console.log(z);
  if (process.argv[2]) writeFileSync(process.argv[2], JSON.stringify(t, null, 1));
}
