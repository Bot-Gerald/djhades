// Baut die Webseite nach `webseite/fertig/`: ein Ordner aus lauter Dateien, den jeder Webserver ausliefern kann.
//
// Alles außer den Seiten und Bildern steckt in zwei Ordnern, deren Name sich mit dem Inhalt ändert: `v-…` (Module, Stil, Rechenkern) und
// `klang-…` (die Aufnahmen).
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { baueStueck } from './stuecke.mjs';

const HIER = path.dirname(fileURLToPath(import.meta.url)), BAUM = path.dirname(HIER);
const SEITE = path.join(HIER, 'seite'), UI = path.join(BAUM, 'ui'), ZIEL = path.join(HIER, 'fertig'), TON = path.join(HIER, 'ton');
/** Hier entsteht, was am Ende `v-<Kennung>` heißt. */
const NEU = path.join(ZIEL, '.neu');
const lies = (p) => fs.readFileSync(p, 'utf8').replace(/\r\n/g, '\n').replace(/^\uFEFF/, '');
const schreibe = (p, was) => { fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, was); };
const kopf = '/* DJ HADES, MPL-2.0. Quelltext: https://github.com/Bot-Gerald/djhades */\n';

/** Genau einmal ersetzen. Fehlt die Stelle, hat sich das Programm geändert, und der Bau hält an. */
function ersetze(text, alt, neu, wo) {
  const n = text.split(alt).length - 1;
  if (n !== 1) throw new Error(`${wo}: „${alt.slice(0, 60)}“ steht ${n}-mal da, erwartet einmal.`);
  return text.replace(alt, () => neu);
}

/** Was dieser Bau hinterlässt; alles andere im Ziel räumt er am Ende weg. */
const bleibt = new Set();
const HTACCESS = '<IfModule mod_headers.c>\n  Header set Cache-Control "public, max-age=31536000, immutable"\n</IfModule>\n';
/**
 * Ein Ordner, dessen Name aus dem Inhalt kommt: `dateien` ist Name → Pfad der Quelle. Ein Name steht für genau einen Inhalt, darum muss der Browser nie
 * nachfragen, und liegt der Ordner schon vom letzten Bau da, ist nichts zu tun.
 */
function ordner(art, dateien) {
  const h = createHash('sha256');
  let mb = 0;
  for (const [name, von] of [...dateien].sort(([x], [y]) => (x < y ? -1 : 1))) { const roh = fs.readFileSync(von); mb += roh.length / 1e6; h.update(`${name}\n`).update(roh); }
  const name = `${art}-${h.digest('hex').slice(0, 10)}`, ziel = path.join(ZIEL, name);
  // Die .htaccess kommt zuletzt: Fehlt sie, ist ein früherer Bau mittendrin abgebrochen.
  if (!fs.existsSync(path.join(ziel, '.htaccess'))) { for (const [n, von] of dateien) schreibe(path.join(ziel, n), fs.readFileSync(von)); schreibe(path.join(ziel, '.htaccess'), HTACCESS); }
  bleibt.add(name);
  return { name, mb };
}
/** Gibt dem fertigen Ordner mit Modulen und Kern seinen Namen. Ein Virenwächter hält frische Dateien kurz fest, darum ein paar Versuche. */
function taufe(von, art) {
  const h = createHash('sha256'), ruhe = new Int32Array(new SharedArrayBuffer(4));
  for (const f of fs.readdirSync(von, { recursive: true }).map((x) => x.replaceAll('\\', '/')).sort()) { const p = path.join(von, f); if (fs.statSync(p).isFile()) h.update(`${f}\n`).update(fs.readFileSync(p)); }
  const name = `${art}-${h.digest('hex').slice(0, 10)}`;
  schreibe(path.join(von, '.htaccess'), HTACCESS);
  bleibt.add(name);
  fs.rmSync(path.join(ZIEL, name), { recursive: true, force: true });
  for (let i = 0; ; i += 1) { try { fs.renameSync(von, path.join(ZIEL, name)); return name; } catch (fehler) { if (i > 40) throw fehler; Atomics.wait(ruhe, 0, 0, 100); } }
}
/** Bilder und Filme behalten ihren Namen: kopiert wird, was fehlt oder sich geändert hat. */
function gleiche(wohin, dateien) {
  const ziel = path.join(ZIEL, wohin), soll = new Set(dateien.keys());
  bleibt.add(wohin);
  for (const [name, von] of dateien) { const z = path.join(ziel, name), q = fs.statSync(von), d = fs.existsSync(z) ? fs.statSync(z) : null; if (d?.size === q.size && d.mtimeMs >= q.mtimeMs) continue; schreibe(z, fs.readFileSync(von)); }
  if (fs.existsSync(ziel)) for (const f of fs.readdirSync(ziel, { recursive: true }).map((x) => x.replaceAll('\\', '/'))) if (/\.\w+$/.test(f) && !soll.has(f)) fs.rmSync(path.join(ziel, f));
}

// ── Module ───────────────────────────────────────────────────────────────────
const AENDERN = {
  'abgriff.js': (t) => ersetze(ersetze(ersetze(t,
    "import { beobachteEreignisse, token } from './websocket.js';", "import { beobachteEreignisse, token } from './websocket.js';\nimport { Messdraht as WebSocket } from '../../studio/messdraht.js';", 'abgriff.js'),
    "fetch(adresse(), { cache: 'no-store' })", 'Promise.resolve({ status: 204 })', 'abgriff.js'),
    /new WebSocket\(`[^\n]*`\)/.exec(t)?.[0] ?? '?', 'new WebSocket()', 'abgriff.js'),
  // Wer im Browser nach dem Mikrofon gefragt wird, darf sich Zeit lassen.
  'mikrofon.js': (t) => ersetze(ersetze(t, 'const ANTWORT_MS = 12000;', 'const ANTWORT_MS = 600000;', 'mikrofon.js'), 'Die Engine antwortet nicht.', 'Das Mikrofon antwortet nicht.', 'mikrofon.js'),
};
const ERSATZ = Object.fromEntries(['websocket.js', 'schnitt-stimme-engine.js'].map((n) => [n, path.join(SEITE, 'ersatz', n)]));

/** Zeilenkommentare und Kommentarblöcke, die eine ganze Zeile füllen. Was hinter Quelltext steht, bleibt. */
function ohneKommentare(t) {
  const aus = [];
  let block = false;
  for (const zeile of t.split('\n')) {
    const z = zeile.trim();
    if (block) { if (z.includes('*/')) { block = false; const rest = z.slice(z.indexOf('*/') + 2).trim(); if (rest) aus.push(rest); } continue; }
    if (z.startsWith('/*')) { const e = z.indexOf('*/'); if (e < 0) { block = true; continue; } const rest = z.slice(e + 2).trim(); if (rest) aus.push(rest); continue; }
    if (z.startsWith('//') || !z) continue;
    aus.push(zeile.trimEnd());
  }
  return `${aus.join('\n')}\n`;
}
const importe = (t) => [...t.matchAll(/(?:from|import)\s*\(?\s*['"]([^'"]+\.js)['"]/g)].map((m) => m[1]);

/** Die eigenen Module der Seite, von `seite/` aus. */
const eigene = () => fs.readdirSync(SEITE, { recursive: true }).map((x) => x.replaceAll('\\', '/')).filter((x) => x.endsWith('.js') && !x.startsWith('ersatz/'));
/** Alles, was die Seite aus `ui/js` braucht: Name → fertiger Text. Schreibt nichts. */
export function sammleModule() {
  const offen = new Set(), fertig = new Map();
  for (const f of eigene()) for (const i of importe(lies(path.join(SEITE, f)))) if (/^(\.\.?\/)+programm\/js\//.test(i)) offen.add(i.slice(i.lastIndexOf('/') + 1));
  while (offen.size) {
    const [name] = offen;
    offen.delete(name);
    if (fertig.has(name)) continue;
    let t = lies(ERSATZ[name] ?? path.join(UI, 'js', name));
    if (AENDERN[name]) t = AENDERN[name](t);
    t = ohneKommentare(t);
    // Die Seite legt im Browser nichts ab: Was sich ein Modul merken will, gilt, solange sie offen ist.
    if (/\blocalStorage\b/.test(t)) t = `import { fluechtig } from '../../studio/fluechtig.js';\n${t.replace(/(?:(?:window|globalThis)\.)?\blocalStorage\b/g, 'fluechtig')}`;
    for (const i of importe(t)) if (i.startsWith('./')) offen.add(i.slice(2));
    fertig.set(name, t);
  }
  return fertig;
}
function baueModule(klang, ton) {
  const ziel = path.join(NEU, 'programm', 'js'), fertig = sammleModule();
  fs.mkdirSync(ziel, { recursive: true });
  for (const f of eigene()) schreibe(path.join(NEU, f), kopf + ohneKommentare(lies(path.join(SEITE, f))).replace('@klang@', klang).replace('@ton@', ton));
  for (const [name, t] of fertig) schreibe(path.join(ziel, name), kopf + t);
  const kb = [...fertig.values()].reduce((s, t) => s + t.length, 0) / 1024;
  console.log(`Module: ${fertig.size}, ${kb.toFixed(0)} KB`);
  return [...fertig.keys()].sort();
}

// ── Englisch ─────────────────────────────────────────────────────────────────
/** Die Gerätefenster sprechen Englisch wie im Programm (`ui/js/sprache.js`), nur mit einem kleinen Wörterbuch: Es bleibt, was in den
 *  kopierten Modulen oder im Katalog vorkommt. Welche Sprache gilt, sagt die Seite. */
function baueEnglisch() {
  let t = lies(path.join(UI, 'js', 'sprache.js'));
  const a = t.indexOf('  let wahl = null;'), e = t.indexOf('  const api = {');
  if (a < 0 || e < a) throw new Error('sprache.js: Die Wahl der Sprache steht nicht mehr, wo sie stand.');
  t = `${t.slice(0, a)}  const wahl = null, sprache = document.documentElement.lang === 'en' ? 'en' : 'de';\n${t.slice(e)}`;
  t = ersetze(t, "'sprache/en.json'", "new URL('en.json', document.currentScript.src)", 'sprache.js');
  t = ersetze(t, "    const l = document.createElement('link'); l.rel = 'stylesheet'; l.href = 'css/sprache-en.css'; document.head.append(l);\n", '', 'sprache.js');
  schreibe(path.join(NEU, 'programm', 'sprache.js'), kopf + ohneKommentare(t));
  const js = path.join(NEU, 'programm', 'js'), klar = (x) => x.replace(/\\u([0-9a-fA-F]{4})/g, (_, h) => String.fromCharCode(parseInt(h, 16))).replace(/\\(['"])/g, '$1').replace(/\\n/g, '\n').replace(/\u00ad/g, '');
  const korpus = klar(fs.readdirSync(js).map((f) => lies(path.join(js, f))).join('\n') + lies(path.join(NEU, 'studio', 'katalog.json')));
  // Fünfzehntausend Sätze in zweieinhalb Megabyte zu suchen dauert; solange beides gleich bleibt, gilt das letzte Ergebnis.
  const en = lies(path.join(UI, 'sprache', 'en.json')), merk = path.join(os.tmpdir(), `hades-webseite-woerter-${createHash('sha256').update(korpus).update(en).digest('hex').slice(0, 16)}.json`);
  if (!fs.existsSync(merk)) fs.writeFileSync(merk, JSON.stringify(Object.entries(JSON.parse(en)).filter(([de]) => de.split('{}').map((x) => x.trim()).filter((x) => x.length > 1).every((x) => korpus.includes(x)))));
  const buch = JSON.parse(fs.readFileSync(merk, 'utf8'));
  schreibe(path.join(NEU, 'programm', 'en.json'), JSON.stringify(Object.fromEntries(buch)));
  console.log(`Wörterbuch: ${buch.length} Sätze`);
}

// ── Stil ─────────────────────────────────────────────────────────────────────
const zwischen = (t, von, bis, wo) => {
  const a = t.indexOf(von), e = t.indexOf(bis, a + von.length);
  if (a < 0 || e < 0) throw new Error(`${wo}: „${(a < 0 ? von : bis).slice(0, 50)}“ fehlt.`);
  return t.slice(a, e);
};
const stilKurz = (t) => t.replace(/\/\*[^]*?\*\//g, '').replace(/[ \t]+$/gm, '').replace(/\n{2,}/g, '\n').replace(/^\s+/gm, (m) => m.replace(/ {2,}/g, ' '));
function baueStil() {
  const css = (n) => lies(path.join(UI, 'css', n)), index = css('index.css'), dock = css('seq-dock.css'), grund = css('grund.css');
  const teile = [
    zwischen(index, ':root {\n  /* Flächen', '/* ── Hellmodus', 'index.css'),
    `${zwischen(index, ':root[data-thema="hell"] {', '\n}\n', 'index.css')}\n}\n`,
    zwischen(index, '.dreh {', '/* Drei-Band-Isolator */', 'index.css'),
    zwischen(index, 'input[type="text"],\ninput[type="search"]', 'input[type="checkbox"] {', 'index.css'),
    zwischen(grund, '.wertblase {', '/* ──', 'grund.css'),
    ...['geraet.css', 'schrittfeld.css', 'geraet-acid.css', 'geraet-trommel.css', 'geraet-styx.css'].map(css),
    zwischen(dock, '.dock-geraet-front {', '.dock-geraet-front[hidden]', 'seq-dock.css'),
    zwischen(dock, '/* Dieselbe Front im Dock', '.seq-arbeitsplatz[data-dock-ziel', 'seq-dock.css'),
    ...['geraet-chor.css', 'geraet-wand.css'].map(css),
    // „Welches Mikrofon?“: das einzige Menü, das außerhalb eines Geräts aufgeht.
    zwischen(css('seq-arbeitsplatz.css'), '.seq-geraete-menue {', '/* Das Menü am Regler', 'seq-arbeitsplatz.css'),
    '.seq-geraete-menuepunkt { font-family: var(--schrift-platte); }\n',
    'html[lang="en"] .wortstapel > [data-wort-en]::before { content: attr(data-wort-en); }\n.sym-sprite { position: absolute; }\n',
  ];
  schreibe(path.join(NEU, 'programm', 'geraete.css'), kopf + teile.map(stilKurz).join('\n'));
  for (const f of fs.readdirSync(SEITE).filter((x) => x.endsWith('.css'))) schreibe(path.join(NEU, f), kopf + stilKurz(lies(path.join(SEITE, f))));
}

/** Alle Module, die ein fertiges Modul beim Start braucht, mit ihm selbst: Der Browser holt sie auf einmal statt eines nach dem anderen. */
function huelle(start) {
  const da = new Set(), offen = [start];
  while (offen.length) { const f = offen.pop(); if (da.has(f)) continue; da.add(f); for (const [, i] of lies(path.join(NEU, f)).matchAll(/(?:^|\n)\s*(?:import|export)\b(?!\s*\()[^;'"]*?(?:from\s*)?['"](\.[^'"]+\.js)['"]/g)) offen.push(path.posix.join(path.posix.dirname(f), i)); }
  return [...da];
}
const vorab = (start, weg = '') => huelle(start).map((f) => `<link rel="modulepreload" href="${weg}${f}">`).join('\n');

// ── Kern und Katalog ─────────────────────────────────────────────────────────
async function baueKern() {
  const wasm = fs.readFileSync(path.join(HIER, 'kern', 'target', 'wasm32-unknown-unknown', 'release', 'hades_browserkern.wasm'));
  const spur = /[A-Za-z]:\\Users\\|\/home\/|\/Users\//.exec(wasm.toString('latin1'));
  if (spur) throw new Error('Im Kern stehen Pfade dieses Rechners. Mit webseite/kern/bauen.mjs bauen, das nimmt sie heraus.');
  const genannt = new Set(JSON.parse(lies(path.join(HIER, 'lizenztexte.json'))).map((l) => l.name));
  for (const [, n] of wasm.toString('latin1').matchAll(/\/(?:rust\/deps|cargo\/registry\/src\/[^/]+)\/([a-z][\w-]*?)-\d+\.\d/g)) if (!genannt.has(n)) throw new Error(`Im Kern steckt ${n}, auf der Lizenzseite fehlt es: „node webseite/lizenzen.mjs“ rufen.`);
  schreibe(path.join(NEU, 'studio', 'kern.wasm'), wasm);
  // Der Katalog kommt aus demselben Kern: Regler und Rechnung können nicht auseinanderlaufen.
  const { instance: { exports: w } } = await WebAssembly.instantiate(wasm, {});
  const n = w.hades_katalog(), katalog = JSON.parse(new TextDecoder().decode(new Uint8Array(w.memory.buffer, w.hades_ablage(0), n)));
  schreibe(path.join(NEU, 'studio', 'katalog.json'), JSON.stringify(katalog));
  // Die Stücke, die der Kern spielen kann: die drei, die nur aus Geräten bestehen.
  for (const k of ['spacerace', 'spacechase', 'spacedrive']) schreibe(path.join(NEU, 'studio', `stueck-${k}.json`), JSON.stringify(baueStueck(k)));
  console.log(`Kern: ${(wasm.length / 1024).toFixed(0)} KB, Katalog ${(n / 1024).toFixed(0)} KB, ${katalog.geraetearten.length} Geräte`);
  return katalog;
}

// ── Tracks ───────────────────────────────────────────────────────────────────
const DIENSTE = [['spotify', 'Spotify'], ['apple', 'Apple Music'], ['youtube', 'YouTube Music'], ['amazon', 'Amazon Music']];
/** Die Tracks in der Reihenfolge der Seite, jeder in der Farbe seines Covers. */
const TRACKS = [['spacerace', '#62f03f'], ['spacechase', '#ff4d4d'], ['spacedrive', '#ffe11f'], ['hades110', '#22d3c5'], ['orion137', '#b06cff'], ['galaxy144', '#ffa03a']];
const lesJson = (...p) => JSON.parse(lies(path.join(...p)));
const hoerliste = () => JSON.parse(lies(path.join(HIER, 'hoeren.json')));
/** Was die Seite über einen Track weiß: `dauer` ist die der Aufnahme, `bis` der letzte Taktstrich, so weit reicht das Notenbild. Wo er zu hören ist, sagt allein `hoeren.json`; ohne Eintrag steht dort „Bald bei Spotify & Co.“ */
export function tracks() {
  const messung = path.join(TON, 'ton.json'), ton = fs.existsSync(messung) ? lesJson(messung).stuecke : {}, liste = lesJson(UI, 'startprojekte', 'verzeichnis.json').projekte, hoeren = hoerliste();
  return TRACKS.map(([k, farbe]) => {
    const { titel, muster: [m] } = liste.find((p) => p.kennung === k), bis = m.takte * 240 / m.bpm * (m.doppelzeit ? 2 : 1), dauer = ton[k]?.dauerS ?? bis;
    return { k, titel, farbe, bpm: Math.round(m.bpm), dauer, bis: Math.min(bis, dauer), hoeren: hoeren[k] ?? null };
  });
}
/** Die vier Zeichen der Dienste mit ihren Links. Amazon führt Deutschland und den Rest unter zwei Adressen, bei einem Künstler auch unter zwei Nummern. */
const zeichenreihe = (wer, wo) => DIENSTE.map(([d, name]) => {
  const adresse = d !== 'amazon' ? wo[d] : Array.isArray(wo[d]) ? `[[${wo[d][0]}||${wo[d][1]}]]` : `[[https://music.amazon.de||https://music.amazon.com]]${wo[d]}`;
  return `<a href="${adresse}" target="_blank" rel="noopener" aria-label="[[${wer} auf ${name}||${wer} on ${name}]]" title="${name}"><img src="{wurzel}bild/dienste/${d}.svg" width="44" height="44" alt=""></a>`;
}).join('');
/** Wo man den Track hört: je Track ein Block, die Seite zeigt den des Tracks auf der Bühne. */
const dienste = () => tracks().map(({ k, titel, hoeren: wo }, i) => `<p class="mu-dienste" data-fuer="${k}"${i ? ' hidden' : ''}>${wo ? zeichenreihe(titel, wo) : '[[Bald bei Spotify &amp; Co.||Coming soon to Spotify &amp; co.]]'}</p>`).join('');
/** Das Profil von DjJohan bei jedem Dienst. */
const profil = () => zeichenreihe('DjJohan', hoerliste().djjohan);
const auswahl = () => tracks().map(({ k, titel, dauer }, i) => `<li><button type="button" data-track="${k}" aria-pressed="${!i}"><span class="mu-bild"><img src="{wurzel}bild/tracks/${k}.webp" width="560" height="560" alt=""><i></i></span><b>${titel}</b><small>DjJohan · ${Math.floor(Math.round(dauer) / 60)}:${String(Math.round(dauer) % 60).padStart(2, '0')}</small></button></li>`).join('\n');

// ── Laufende Bilder ──────────────────────────────────────────────────────────
/** Ein Film aus dem laufenden Programm, wo es ihn in beiden Sprachen gibt, sonst das bewegte Bild aus der Doku. Beides läuft nur, solange man
   es sieht. */
const hatFilm = (name) => ['de', 'en'].every((s) => ['mp4', 'webp'].every((x) => fs.existsSync(path.join(HIER, 'film', `${name}-${s}.${x}`))));
const laufbild = (name, lebt, b, h, sagt = '', art = '') => (hatFilm(name)
  ? `<video${art} data-film src="{wurzel}film/${name}-[[de||en]].mp4" poster="{wurzel}film/${name}-[[de||en]].webp" width="${b}" height="${h}" muted loop playsinline disablepictureinpicture preload="none"${sagt ? ` role="img" aria-label="${sagt}"` : ' aria-hidden="true"'}></video>`
  : lebt.endsWith('.svg') ? `<img${art} src="{wurzel}bild/${name}-[[de||en]].svg" width="${b}" height="${h}" loading="lazy" alt="${sagt}">`
    : `<img src="{wurzel}bild/${name}-[[de||en]].webp" data-lebt="{wurzel}bild/${lebt}-[[de||en]].webp" width="${b}" height="${h}" alt="${sagt}" loading="lazy" decoding="async">`);
/** Ein Gespräch: breit für den Rechner, hoch fürs Handy, denn quer wäre die Schrift dort fünf Bildpunkte klein. */
const gespraech = (n, h, hoch) => `${laufbild(n, '.svg', 880, h, ORTE[n], ' class="nur-breit"')}${laufbild(`${n}-hoch`, '.svg', 464, hoch, ORTE[n], ' class="nur-schmal"')}`;
const filme = () => { const von = path.join(HIER, 'film'); return new Map(!fs.existsSync(von) ? [] : fs.readdirSync(von, { recursive: true }).map((x) => x.replaceAll('\\', '/')).filter((x) => /-(?:de|en)\.(?:mp4|webp)$/.test(x) && hatFilm(x.replace(/-(?:de|en)\.\w+$/, ''))).map((x) => [x, path.join(von, x)])); };
const ORTE = { assistent: '[[Ein Gespräch mit einem Assistenten, daneben entsteht der Beat||A conversation with an assistant while the beat takes shape]]', umbau: '[[Ein Gespräch: Das Programm wird lila, ein Teil verschwindet, ein neues Gerät entsteht||A conversation: the program turns purple, a part disappears, a new device appears]]', studio: '[[Das Studio spielt SpaceRace: oben die Spuren, darunter wechseln Noten, Gerät, Fahrten, Effekte und Mixer.||The studio playing SpaceRace: tracks on top, below them notes, device, automation, effects and mixer in turn.]]', pult: '[[Das Pult: zwei Stücke mit Wellenform, Mischer und Bibliothek.||The decks: two songs with waveform, mixer and library.]]', schnitt: '[[Der Schnitt: Clips auf der Zeitachse.||The editor: clips on a timeline.]]' };

// ── Geräte ───────────────────────────────────────────────────────────────────
/** Die Wand: Geräteart im Katalog und der Name, unter dem ihr Bild liegt. */
const WAND = [['clubdrums', 'thanatos'], ['analogdrums', 'kerberos'], ['percussion', 'asphodelos'], ['acidbass', 'charon'], ['monosynth', 'lethe'], ['phasesynth', 'empusa'], ['stringbass', 'tantalos'], ['wavetable', 'phlegethon'], ['choir', 'threnos'], ['supersaw', 'makaria'], ['tutti', 'hekate'], ['strings', 'klotho'], ['brass', 'misenos'], ['keys', 'elpenor'], ['guitar', 'tisiphone'], ['lightdrums', 'hypnos'], ['slicer', 'kokytos'], ['transitionfx', 'styx']];
/** Was es ist, in einem Wort oder zweien. */
const WAS = { thanatos: ['Club-Drums', 'Club drums'], kerberos: ['Analoge Drums', 'Analog drums'], asphodelos: ['Congas und Glocken', 'Congas and bells'], charon: ['Acid', 'Acid'], lethe: ['Bass und Leads', 'Bass and leads'], empusa: ['Synth mit Biss', 'Synth with bite'], tantalos: ['Bass auf einer Saite', 'Bass on a string'], phlegethon: ['Wavetable', 'Wavetable'], threnos: ['Chor', 'Choir'], makaria: ['Supersaw', 'Supersaw'], hekate: ['Orchester mit Chor', 'Orchestra with choir'], klotho: ['Streicher', 'Strings'], misenos: ['Trompeten', 'Trumpets'], elpenor: ['Klavier und Orgel', 'Piano and organ'], tisiphone: ['E-Gitarre', 'Electric guitar'], hypnos: ['Leichte Drums', 'Light drums'], kokytos: ['Samples', 'Samples'], styx: ['Riser und Drops', 'Risers and drops'] };
export const wand = () => WAND.map(([art, name]) => { const Name = name[0].toUpperCase() + name.slice(1); return `<li><button type="button" data-geraet="${art}">${laufbild(`geraete/${name}`, `geraete/live/${name}`, 1040, 423)}<b>${Name}</b><span>[[${WAS[name].join('||')}]]</span></button></li>`; }).join('\n');

// ── Bilder ───────────────────────────────────────────────────────────────────
/** Die kleinen liegen in `seite/bild`; Zeichen und Programmbilder kommen von dort, wo Programm und Doku sie haben: Name → Datei. */
export function bilder() {
  const doku = path.join(BAUM, 'docs', 'bilder'), aus = new Map(), eigen = path.join(SEITE, 'bild');
  for (const f of fs.readdirSync(eigen, { recursive: true }).map((x) => x.replaceAll('\\', '/'))) if (/\.\w+$/.test(f)) aus.set(f, path.join(eigen, f));
  for (const s of ['de', 'en']) {
    aus.set(`teilen-${s}.jpg`, path.join(SEITE, `teilen-${s}.jpg`));
    for (const n of ['assistent', 'umbau', 'assistent-hoch', 'umbau-hoch']) aus.set(`${n}-${s}.svg`, path.join(doku, `${n}-${s}.svg`));
    for (const n of ['studio', 'pult', 'schnitt']) for (const art of ['', '-live']) aus.set(`programm/${n}${art}-${s}.webp`, path.join(doku, `${n}${art}-${s}.webp`));
    for (const [, n] of WAND) for (const art of ['', 'live/']) aus.set(`geraete/${art}${n}-${s}.webp`, path.join(doku, 'geraete', `${art}${n}-${s}.webp`));
  }
  return aus;
}
const baueBilder = () => gleiche('bild', bilder());

// ── Angaben, die nur der Betreiber kennt ─────────────────────────────────────
/** Name, Anschrift und Hoster stehen in `webseite/angaben.json`, nie in der Ablage (Vorlage: `angaben.vorlage.json`). Was fehlt, steht
 *  gut sichtbar auf der Seite, und der Bau nennt es. */
function angaben() {
  const datei = path.join(HIER, 'angaben.json'), a = fs.existsSync(datei) ? JSON.parse(lies(datei)) : {}, fehlt = new Set(), wort = { name: 'Name', strasse: 'Straße', ort: 'PLZ und Ort', land: 'Land' };
  const stand = new Date().toISOString().slice(0, 10), was = (k) => { if (a[k]) return a[k]; fehlt.add(wort[k]); return `[${wort[k]}]`; };
  const zeilen = (en) => [was('name'), was('strasse'), was('ort'), en && was('land') === 'Deutschland' ? 'Germany' : was('land')];
  // Name, Anschrift und Mail sind ein Bild, das die Farbe der Schrift annimmt: Man kann es nicht markieren, und im Quelltext steht nichts, was ein Sammler läse. Vorleseprogramme
  // bekommen den Text vom Skript (`thema.js`), denn ein Impressum, das nicht jeder lesen kann, wäre keins.
  const bild = (z) => `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="${z.length * 28}"><g font-family="system-ui,-apple-system,Segoe UI,Roboto,Noto Sans,sans-serif" font-size="18">${z.map((t, i) => `<text y="${i * 28 + 20}">${verschluesselt(t)}</text>`).join('')}</g></svg>`;
  bleibt.add('kontakt'); fs.rmSync(path.join(ZIEL, 'kontakt'), { recursive: true, force: true }); schreibe(path.join(ZIEL, 'kontakt', '.htaccess'), '<IfModule mod_headers.c>\n  Header set X-Robots-Tag "noindex"\n</IfModule>\n');
  for (const [s, en] of [['de', false], ['en', true]]) schreibe(path.join(ZIEL, 'kontakt', `${s}.svg`), bild(zeilen(en)));
  if (a.email) schreibe(path.join(ZIEL, 'kontakt', 'mail.svg'), bild([a.email])); if (a.telefon) schreibe(path.join(ZIEL, 'kontakt', 'telefon.svg'), bild([a.telefon]));
  // Ob Zugriffe gespeichert werden, entscheidet, wer den Server betreibt: 0 Tage heißt gar nicht, ohne Angabe steht nur da, dass es sein kann.
  const tage = a.protokollTage, protokoll = (en) => (tage === 0 ? (en ? 'It is not stored.' : 'Gespeichert wird sie nicht.') : tage > 0 ? (en ? `Access records with the IP address are kept there for no more than ${tage} days, to detect faults and attacks.` : `Zugriffe werden dort höchstens ${tage} Tage mit IP-Adresse gespeichert, um Störungen und Angriffe zu erkennen.`)
    : en ? 'Its operator may keep access records with the IP address for a short time to detect faults and attacks.' : 'Dessen Betreiber kann Zugriffe mit IP-Adresse für kurze Zeit speichern, um Störungen und Angriffe zu erkennen.');
  const weg = (art, wort, was) => (wort ? `<a class="alsbild ${art}" href="#" data-a="${Buffer.from(wort).toString('base64')}" aria-label="${was}"></a>` : '');
  const teil = (en) => ({ anschrift: `<p class="alsbild anschrift" role="img" data-a="${Buffer.from(zeilen(en).join(', ')).toString('base64')}" aria-label="${en ? 'Name and address' : 'Name und Anschrift'}"></p>`, mail: weg('mail', a.email, 'E-Mail'), telefon: weg('telefon', a.telefon, en ? 'Phone' : 'Telefon'), protokoll: protokoll(en), hoster: sicher(a.hoster ?? ''), postfach: sicher(a.postfach ?? ''), stand });
  return { fehlt, fuelle: (t, en) => t.replace(/<!-- wenn (\w+) -->([^]*?)<!-- \/wenn -->/g, (_, k, w) => (a[k] ? w : '')).replace(/@(\w+)@/g, (_, k) => teil(en)[k]) };
}
const verschluesselt = (t) => [...t].map((z) => `&#${z.codePointAt(0)};`).join('');
const sicher = (t) => String(t).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const lizenztexte = () => JSON.parse(lies(path.join(HIER, 'lizenztexte.json'))).map((l) => `<details><summary>${sicher(l.name)} ${sicher(l.version)} <small>${sicher(l.lizenz)}</small></summary><pre>${sicher(l.text)}</pre></details>`).join('\n');

/** Zeichen und Schriftzug als Zeichnung in der Seite, in der Farbe der Schrift. */
const pfadAus = (svg) => / d="([^"]+)"/.exec(lies(path.join(UI, 'bild', svg)))[1];
const zeichen = () => `<svg viewBox="0 0 512 512"><path fill="currentColor" d="${pfadAus('zeichen-klein.svg')}"/></svg>`;
/** Eine Zeichnung aus `seite/zeichen`, in den Farben der Seite. Dieselben Zeichen stehen auf der GitHub-Startseite. */
const zeichnung = (name) => lies(path.join(SEITE, 'zeichen', `${name}.svg`)).trim().replace('<svg xmlns="http://www.w3.org/2000/svg"', '<svg aria-hidden="true"').replaceAll('{hell}', 'currentColor').replaceAll('{grund}', 'var(--s-blase)');
const schriftzug = () => `<svg class="schriftzug" viewBox="0 0 3275.2 512" role="img" aria-label="DJ HADES"><path fill="currentColor" fill-rule="evenodd" d="${pfadAus('schriftzug.svg')}"/></svg>`;

// ── Seiten ───────────────────────────────────────────────────────────────────
/** Eine Vorlage, zwei Sprachen: `[[deutsch||englisch]]`. `{wurzel}` ist der Weg zurück zum Anfang der Seite, `{teile}` der in den Ordner
 *  mit Modulen, Stil und Rechenkern. */
function baueSeiten(vor, teile) {
  const a = angaben();
  for (const f of fs.readdirSync(SEITE).filter((x) => x.endsWith('.html'))) {
    const t = lies(path.join(SEITE, f)).replace('<!-- vorab -->', () => vor).replace('<!-- dienste -->', dienste).replaceAll('<!-- profil -->', profil).replace('<!-- wahl -->', auswahl).replaceAll('<!-- zeichen -->', zeichen).replace('<!-- schriftzug -->', schriftzug).replace(/<!-- z (\w+) -->/g, (_, n) => zeichnung(n)).replace('<!-- wand -->', wand).replace(/<!-- film (\w+) -->/g, (_, n) => (n === 'assistent' ? gespraech(n, 372, 676) : n === 'umbau' ? gespraech(n, 424, 838) : laufbild(`programm/${n}`, `programm/${n}-live`, 1600, 1000, ORTE[n]))).replace('<!-- lizenztexte -->', lizenztexte), name = f === 'vorlage.html' ? 'index.html' : f;
    for (const [i, ordner] of ['', 'en'].entries()) {
      const daten = JSON.stringify(f === 'vorlage.html' ? { stuecke: tracks().map(({ k, titel, farbe, bpm, dauer, bis }) => ({ k, titel, farbe, bpm, dauer, bis })) } : null).replaceAll('<', '\\u003c');
      const fertig = t.replace(/\[\[([^]*?)\|\|([^]*?)\]\]/g, (_, de, en) => (i ? en : de)).replaceAll('{teile}', `{wurzel}${teile}/`).replaceAll('{wurzel}', f === '404.html' ? '/' : i ? '../' : ''); // die 404 kommt aus jeder Tiefe
      if (/\[\[|\]\]|\{(?:wurzel|teile)\}/.test(fertig)) throw new Error(`${f}: eine Marke blieb stehen`);
      schreibe(path.join(ZIEL, ordner, name), a.fuelle(fertig, !!i).replace('<!-- daten -->', () => `<script type="application/json" id="daten">${daten}</script>`));
    }
  }
  if (a.fehlt.size) console.log(`⚠ Impressum und Datenschutz: Es fehlt ${[...a.fehlt].join(', ')} (webseite/angaben.json, Vorlage angaben.vorlage.json)`);
}

// ── Klangbänke ───────────────────────────────────────────────────────────────
/** Die Aufnahmen; gibt den Namen ihres Ordners. */
function baueBaenke() {
  const von = path.join(HIER, 'baenke'), da = fs.existsSync(von) ? fs.readdirSync(von).filter((x) => x.endsWith('.bank')) : [];
  if (da.length !== 9) throw new Error(`Klangbänke: ${da.length} von 9. Erst „python -I webseite/klangbaenke.py <klangbaenke> webseite/baenke“ rufen.`);
  const { name, mb } = ordner('klang', new Map([['uebungsstimme.wav', path.join(UI, 'klang', 'uebungsstimme.wav')], ...da.map((f) => [f, path.join(von, f)])]));
  console.log(`Klangbänke: ${da.length}, ${mb.toFixed(1)} MB`);
  return name;
}

// ── Ton ──────────────────────────────────────────────────────────────────────
/** Die Tracks als ganze Dateien. */
function baueTon() {
  const da = TRACKS.map(([k]) => `${k}.m4a`), fehlt = da.filter((f) => !fs.existsSync(path.join(TON, f)));
  if (fehlt.length) throw new Error(`Es fehlt ${fehlt.join(', ')}: „node webseite/ton.mjs“ rufen.`);
  const { name, mb } = ordner('ton', new Map(da.map((f) => [f, path.join(TON, f)])));
  console.log(`Ton: ${mb.toFixed(1)} MB`);
  return name;
}

// ── Der Bau ──────────────────────────────────────────────────────────────────
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  fs.mkdirSync(ZIEL, { recursive: true });
  fs.rmSync(NEU, { recursive: true, force: true });
  baueModule(baueBaenke(), baueTon());
  baueStil();
  await baueKern();
  baueEnglisch();
  const vor = vorab('seite.js', '{teile}');
  baueSeiten(vor, taufe(NEU, 'v'));
  schreibe(path.join(ZIEL, '.htaccess'), lies(path.join(SEITE, 'htaccess.txt')));
  schreibe(path.join(ZIEL, 'robots.txt'), 'User-agent: *\nAllow: /\nSitemap: https://djhades.de/sitemap.xml\n');
  schreibe(path.join(ZIEL, 'sitemap.xml'), '<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><url><loc>https://djhades.de/</loc></url><url><loc>https://djhades.de/en/</loc></url></urlset>\n');
  baueBilder();
  gleiche('film', filme());
  for (const f of ['en', '.htaccess', 'robots.txt', 'sitemap.xml']) bleibt.add(f);
  for (const f of fs.readdirSync(ZIEL)) if (!bleibt.has(f) && !f.endsWith('.html')) fs.rmSync(path.join(ZIEL, f), { recursive: true, force: true });
}
