// Baut die Sätze nach, die die Oberfläche aus Stücken zusammensetzt, und prüft, ob sie ganz auf Englisch herauskommen.
// Unbekanntes wird dabei zu Zorp, Quux, Vexo oder 3, 5, 7, 11, 13.
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { lade } from './dolmetscher.mjs';

const acorn = createRequire(import.meta.url)('internal/deps/acorn/acorn/dist/acorn');
const HIER = fileURLToPath(new URL('.', import.meta.url)), W = join(HIER, '..', '..').replace(/\\/g, '/') + '/';
const alle = (o) => readdirSync(o).flatMap((n) => { const p = join(o, n); return statSync(p).isDirectory() ? alle(p) : n.endsWith('.js') ? [p] : []; });
const GRENZE = 14;
const NAME = /name|titel|wort|label|text|klang|preset|datei|marke|geraet|gerät|art|was|wer|wo\b|satz|ziel|quelle|grund|ort|genre|gruppe|playlist|liste|artist|einheit|kurz/i;
const eins = (a) => [...new Set(a)].slice(0, GRENZE);
function laufe(datei, nimm) {
  const s = readFileSync(datei, 'utf8'); let baum;
  try { baum = acorn.parse(s, { ecmaVersion: 'latest', sourceType: 'module', locations: true, allowHashBang: true }); }
  catch (e) { try { baum = acorn.parse(s, { ecmaVersion: 'latest', sourceType: 'script', locations: true }); } catch (f) { console.error('nicht gelesen', datei, f.message); return; } }
  // Namen: welche const/let-Anfangswerte und kleine Funktionen (eine Rueckgabe) gibt es je Funktionsraum?
  const raum = [new Map()]; let nr = 0;
  const wert = (n, tiefe = 0) => { // -> Liste moeglicher Texte
    if (!n || tiefe > 9) return [platz(n)];
    switch (n.type) {
      case 'Literal': return [n.value === null ? '' : String(n.value)];
      case 'TemplateLiteral': { let aus = ['']; n.quasis.forEach((q, i) => { aus = aus.map((a) => a + (q.value.cooked ?? '')); const e = n.expressions[i]; if (e) { const w = eins(wert(e, tiefe + 1)); aus = kreuz(aus, w); } }); return aus; }
      case 'BinaryExpression': if (n.operator === '+') { const l = wert(n.left, tiefe + 1), r = wert(n.right, tiefe + 1); return textlich(n) ? kreuz(l, r) : [zahl()]; } return [zahl()];
      case 'ConditionalExpression': return eins([...wert(n.consequent, tiefe + 1), ...wert(n.alternate, tiefe + 1)]);
      case 'LogicalExpression': return n.operator === '&&' ? eins(['', ...wert(n.right, tiefe + 1)]) : eins([...wert(n.left, tiefe + 1), ...wert(n.right, tiefe + 1)]);
      case 'ParenthesizedExpression': return wert(n.expression, tiefe + 1);
      case 'AssignmentExpression': return wert(n.right, tiefe + 1);
      case 'SequenceExpression': return wert(n.expressions.at(-1), tiefe + 1);
      case 'ChainExpression': return wert(n.expression, tiefe + 1);
      case 'Identifier': { for (let i = raum.length - 1; i >= 0; i -= 1) if (raum[i].has(n.name)) { const v = raum[i].get(n.name); if (v && v.type !== 'fn' && textlich(v)) { raum[i].set(n.name, null); const w = wert(v, tiefe + 1); raum[i].set(n.name, v); return w; } break; } return [platz(n)]; }
      case 'CallExpression': {
        const c = n.callee;
        if (c.type === 'MemberExpression' && !c.computed) {
          const m = c.property.name;
          if (m === 'join') { // Liste: alles zusammen, und jedes allein
            let l = c.object; while (l.type === 'CallExpression' && l.callee.type === 'MemberExpression' && ['filter', 'slice', 'flat', 'concat', 'sort'].includes(l.callee.property.name)) l = l.callee.object;
            if (l.type === 'ArrayExpression') { const tr = n.arguments[0] ? wert(n.arguments[0], tiefe + 1)[0] : ','; const t = l.elements.map((e) => (e && e.type !== 'SpreadElement' ? wert(e, tiefe + 1).filter(Boolean) : [])); const voll = t.map((x) => x[0]).filter(Boolean); return eins([voll.join(tr), voll.slice(0, 2).join(tr), voll.slice(-2).join(tr), ...t.map((x) => x[1]).filter(Boolean)]); }
            return [name()];
          }
          if (['trim', 'trimEnd', 'trimStart', 'toString', 'normalize', 'padStart', 'padEnd', 'replace', 'replaceAll'].includes(m)) return wert(c.object, tiefe + 1);
          if (['toFixed', 'round', 'floor', 'ceil', 'min', 'max', 'abs'].includes(m)) return [zahl()];
          if (NAME.test(m)) return [name()];
          return [zahl(), name()];
        }
        if (c.type === 'Identifier') { for (let i = raum.length - 1; i >= 0; i -= 1) if (raum[i].has(c.name)) { const v = raum[i].get(c.name); if (v?.type === 'fn' && textlich(v.n)) { raum[i].set(c.name, null); const w = wert(v.n, tiefe + 1); raum[i].set(c.name, v); return w; } break; } }
        return [platz(c)];
      }
      default: return [platz(n)];
    }
  };
  const zahl = () => String([3, 5, 7, 11, 13][nr++ % 5]), name = () => ['Zorp', 'Quux', 'Vexo'][nr++ % 3];
  const WINK = { 'geraet-front-kokytos.js:rest': 'anderen', 'geraet-front-kokytos.js:mehr': ' Das Muster hat jetzt 4 Takte.', 'panels.js:wort': 'breiter', 'geraeteprofil.js:quelle': 'Vorhören' };
  const platz = (n) => { const h = n?.type === 'Identifier' ? WINK[`${datei.split(/[\\/]/).pop()}:${n.name}`] : undefined; if (h) return h; const w = !n ? '' : n.type === 'Identifier' ? n.name : n.type === 'MemberExpression' ? (n.property.name ?? '') : ''; return NAME.test(w) ? name() : zahl(); };
  const kreuz = (a, b) => { const aus = []; for (const y of b) for (const x of a) { aus.push(x + y); if (aus.length >= GRENZE * 3) return eins(aus); } return eins(aus); };
  const textlich = (n, t = 0) => { if (!n || t > 9) return false; switch (n.type) {
    case 'Literal': return typeof n.value === 'string'; case 'TemplateLiteral': return true;
    case 'BinaryExpression': return n.operator === '+' && (textlich(n.left, t + 1) || textlich(n.right, t + 1));
    case 'ConditionalExpression': return textlich(n.consequent, t + 1) || textlich(n.alternate, t + 1);
    case 'LogicalExpression': return textlich(n.right, t + 1) || textlich(n.left, t + 1);
    case 'CallExpression': return n.callee.type === 'MemberExpression' && ['join', 'trim', 'trimEnd', 'replace', 'padStart'].includes(n.callee.property.name);
    default: return false; } };
  const gang = (n, drin) => {
    if (!n || typeof n !== 'object') return;
    if (Array.isArray(n)) { n.forEach((x) => gang(x, drin)); return; }
    if (typeof n.type !== 'string') return;
    const fn = /Function/.test(n.type), block = fn || n.type === 'BlockStatement' || n.type === 'Program';
    if (block) { const m = new Map(); raum.push(m); const koerper = n.type === 'Program' || n.type === 'BlockStatement' ? n.body : [];
      for (const d of koerper) { const v = d.type === 'ExportNamedDeclaration' ? d.declaration : d; if (v?.type === 'VariableDeclaration') for (const x of v.declarations) if (x.id.type === 'Identifier' && x.init) m.set(x.id.name, /Function/.test(x.init.type) ? { type: 'fn', n: rueck(x.init) } : x.init);
        if (v?.type === 'FunctionDeclaration' && v.id) m.set(v.id.name, { type: 'fn', n: rueck(v) }); } }
    const t = (n.type === 'TemplateLiteral' && n.expressions.length) || (n.type === 'BinaryExpression' && n.operator === '+' && textlich(n)) || (n.type === 'CallExpression' && textlich(n));
    if (t && !drin) { nr = 0; let w = []; try { w = wert(n); } catch (e) { console.error(datei, n.loc.start.line, e.message); } nimm(datei, n.loc.start.line, w, s.slice(n.start, n.end)); drin = true; }
    if (n.type === 'CallExpression' && n.callee.type === 'MemberExpression' && n.callee.object.name === 'console') return;
    if (n.type === 'TaggedTemplateExpression') return;
    for (const k of Object.keys(n)) { if (k === 'loc' || k === 'start' || k === 'end' || k === 'type') continue; const v = n[k]; if (v && typeof v === 'object') gang(v, drin && (n.type === 'TemplateLiteral' || n.type === 'BinaryExpression' || n.type === 'ConditionalExpression' || n.type === 'LogicalExpression')); }
    if (block) raum.pop();
  };
  const rueck = (f) => { if (f.body.type !== 'BlockStatement') return f.body; const r = f.body.body.filter((x) => x.type === 'ReturnStatement'); const w = f.body.body.filter((x) => x.type === 'IfStatement' && x.consequent.type === 'ReturnStatement').map((x) => x.consequent); const a = [...w, ...r].map((x) => x.argument).filter(Boolean); return a.length ? a.reduce((x, y) => ({ type: 'ConditionalExpression', consequent: x, alternate: y })) : null; };
  gang(baum, false);
}
{
  const { text } = lade(), kurz = lade({ liste: false }).text;
  const en = JSON.parse(readFileSync(W + 'ui/sprache/en.json', 'utf8'));
  const zerlege = (t) => t.replace(/\S*\.\w\S*/g, ' ').toLowerCase().match(/[a-zäöüß]{2,}/g) ?? [];
  const EN = new Set(), DE = new Set(); for (const [d, e] of Object.entries(en)) { zerlege(d).forEach((w) => DE.add(w)); if (e || !/^[a-zäöüß]+$|\/\//.test(d)) zerlege(e || d).forEach((w) => EN.add(w)); } // „kreisen“ gleich „kreisen“ ist eine Kennung, kein Englisch
  const NUR_DE = /^(?:auf|von|vor|mit|aus|bei|nach|ab|zu|zum|zur|vom|im|ist|sind|hat|und|oder|nicht|noch|je|nur|kein|keine|alle|ein|eine|einen|der|die|das|den|dem|für|über|unter|um|es|sie|du|dein|deine|wird|war|wie|wo|was|wer|wenn|dann|dort|hier|jetzt|schon|sich|bis|ohne|statt|als|am|an)$/;
  const deutsch = (t) => zerlege(t).filter((w) => /[äöüß]/.test(w) || NUR_DE.test(w) && !(['die', 'an', 'am', 'war', 'was', 'hat'].includes(w)) || (DE.has(w) && !EN.has(w)));
  const stehengeblieben = (de, e) => { const vorher = new Set(zerlege(de)); return zerlege(e).filter((w) => vorher.has(w) && !EN.has(w) && !/zorp|quux|vexo|^kib$/.test(w)); };
  const funde = []; let alleTexte = 0;
  const CODE = /^[.#[@<]|\[data-|\]\s|\bvar\(|^[a-z-]+:[^ ]|=>|<\/|;$|^\/|https?:|querySelector|\.js$|\.css$|\w\|\S|\w=[^ ]|\b(?:float|uint|vec2)\b|^[\w-]+$|[a-z]-[a-z]+-[a-z]/;
  for (const p of alle(W + 'ui/js')) laufe(p, (datei, zeile, werte, quelle) => {
    const f = datei.replace(/\\/g, '/').split('/ui/js/')[1]; if (f === 'sprache.js') return;
    for (let w of werte) { if (typeof w === 'string' && /(?:[:—–·]|(?:^| )(?:in|auf|von|vom|nach|wählt|bei|Loop))\s*$/.test(w)) w = w.trimEnd() + ' Zorp'; if (typeof w !== 'string' || !/[A-Za-zÄÖÜäöüß]{2}/.test(w) || CODE.test(w)) continue; if (!deutsch(w).length) continue; alleTexte += 1; const e = text(w), rest = [...new Set([...deutsch(e), ...stehengeblieben(w, e)])], marken = /Zorp|Quux|Vexo|(?<![\d.,:])(?:3|5|7|11|13)(?![\d.,:]*\d)/g, zaehle = (x) => { const m = {}; for (const z of x.match(marken) ?? []) m[z] = (m[z] ?? 0) + 1; return m; }, vor = zaehle(w), nach = zaehle(e);
      const weg = Object.keys(vor).filter((x) => (nach[x] ?? 0) < vor[x]), fehler = [];
      // Kein deutsches Wort uebrig und trotzdem falsch: doppelt, zusammengeklebt, Luecke vor dem Zeichen, ein Satz weniger, anders als auf dem kurzen Weg.
      if (/\b(\p{L}{3,}) \1\b/iu.test(e) && !/\b(\p{L}{3,}) \1\b/iu.test(w)) fehler.push('doppelt'); if (/[a-z][A-Z]/.test(e.replace(/\b(?:dBFS|dBTP|kHz|kB|MiB|GiB|WebView|GitHub|FlacDatei)\b/g, '')) && !/[a-zäöüß][A-ZÄÖÜ]/.test(w)) fehler.push('geklebt');
      if (/\S {2,}\S| [,.;:!?](?:\s|$)/.test(e) && !/\S {2,}\S| [,.;:!?](?:\s|$)/.test(w)) fehler.push('Leerzeichen'); const saetze = (x) => (x.match(/[.!?] (?=\p{Lu}|\d|[„“])/gu) ?? []).length; if (saetze(e) < saetze(w)) fehler.push('Satz verloren');
      if (kurz(w) !== e) fehler.push('kurzer Weg anders'); if (rest.length || weg.length || fehler.length) funde.push({ f, zeile, de: w, en: e, rest: [...rest, ...fehler], weg }); }
  });
  const schablone = (t) => t.replace(/Zorp|Quux|Vexo|(?<![\d.,:])(?:3|5|7|11|13)(?![\d.,:]*\d)/g, '{}').trim(), ausser = new Set(JSON.parse(readFileSync(join(HIER, 'satzbau-ausser.json'), 'utf8')));
  const rest = [...new Map(funde.map((x) => [`${x.f}| ${schablone(x.de)}`, x])).entries()].filter(([k]) => !ausser.has(k));
  process.stdout.write(JSON.stringify({ geprueft: alleTexte, rest: rest.map(([k, x]) => (process.argv.includes('--schablonen') ? k : `${k} → ${x.en} [${(x.rest.length ? x.rest : x.weg).slice(0, 4).join(' ')}] (Zeile ${x.zeile})`)) }, null, 1));
}
