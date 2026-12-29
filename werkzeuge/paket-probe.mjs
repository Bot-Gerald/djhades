// Die Regeln des Packers, jede mit Kontrolle. Alles spielt in einem eigenen Ordner unter dem Ordner des Systems für
// Zwischendateien; die echten Klangbänke werden nicht angefasst.
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BAENKE, FREI, KLANGPAKET, OBERSTER, ZIELE, auspacken, bankMangel, bankliste, benutzerpfade, klaenge, liesMich, packen, pngAusIco, programm, pruefen, relativ } from './paket.mjs';

const STAMM = join(fileURLToPath(new URL('.', import.meta.url)), '..');
const lies = (p) => readFileSync(join(STAMM, p), 'utf8');
const sha = (b) => createHash('sha256').update(b).digest('hex');
const B = String.fromCharCode(92);
let ort; let nummer = 0;
before(() => { ort = mkdtempSync(join(tmpdir(), 'hades-paket-')); });
after(() => rmSync(ort, { recursive: true, force: true }));
const neu = () => { const o = join(ort, String(++nummer)); mkdirSync(o); return o; };

/** Neun winzige Bänke; `aendere` verdirbt eine davon. */
function attrappen(aendere = () => {}) {
  const wurzel = neu();
  for (const b of BAENKE) {
    const klang = Buffer.from(`klang ${b}`); mkdirSync(join(wurzel, b));
    writeFileSync(join(wurzel, b, 'klang.wav'), klang);
    writeFileSync(join(wurzel, b, 'bank.json'), JSON.stringify({ kennung: b, datei: 'klang.wav', sha256: sha(klang), lizenz: { name: 'CC0 1.0' } }));
    writeFileSync(join(wurzel, b, 'LIZENZ.txt'), 'CC0 1.0 Universal');
  }
  aendere(wurzel); return wurzel;
}
/** Ein kleines Programmpaket mit stimmigem Manifest; `aendere` verdirbt es. */
function programmpaket(aendere = () => {}) {
  const inhalt = { 'hades-engine': 'e', 'hades-mcp': 'm', 'ui/index.html': 'u', 'lizenzen/LIZENZEN.md': 'l', 'lizenzen/UEBERSICHT.md': 'ü' }, p = neu();
  for (const [n, t] of Object.entries(inhalt)) { mkdirSync(join(p, n, '..'), { recursive: true }); writeFileSync(join(p, n), t); }
  const e = (n) => ({ path: n, sha256: sha(inhalt[n]) });
  writeFileSync(join(p, 'manifest.json'), JSON.stringify({ manifestVersion: 1, sourceCommit: 'a'.repeat(40), protocolVersion: 5, projectSchemaVersion: 2,
    engine: e('hades-engine'), mcp: { path: 'hades-mcp' }, ui: [e('ui/index.html')], dateien: ['hades-mcp', 'lizenzen/LIZENZEN.md', 'lizenzen/UEBERSICHT.md'].map(e) }));
  writeFileSync(join(p, 'READ ME - LIES MICH.txt'), 'x'); aendere(p); return p;
}
const ausgepackt = (archiv) => { const ziel = neu(); auspacken(archiv, ziel); return join(ziel, OBERSTER); };

test('die Bankliste ist die der Engine, und chor bricht ab', () => {
  const rs = lies('engine/src/audio/klangbank/mod.rs'), ab = rs.indexOf('pub fn ordner(self)');
  const liest = [...rs.slice(ab, rs.indexOf('pub fn name(self)', ab)).matchAll(/Self::\w+ => "([^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual([...liest].sort(), BAENKE);
  assert.equal(bankliste(BAENKE).length, 9);
  assert.throws(() => bankliste([...BAENKE, 'chor']), /der freie Chor heißt chor-frei/);
  assert.throws(() => bankliste(BAENKE.map((b) => (b === 'chor-frei' ? 'Chor' : b))), /der freie Chor heißt chor-frei/);
  assert.throws(() => bankliste(BAENKE.slice(1)), /nicht die der neun/);
  assert.throws(() => bankliste([...BAENKE, 'harfe']), /nicht die der neun/);
});

test('eine Bank ohne freie Lizenz kommt nicht hinaus', () => {
  const bank = (name) => JSON.stringify({ datei: 'klang.wav', sha256: 'a'.repeat(64), ...(name && { lizenz: { name } }) });
  for (const name of FREI) assert.equal(bankMangel(bank(name)), null, name);
  assert.equal(bankMangel(String.fromCharCode(0xfeff) + bank('CC0 1.0')), null);
  assert.match(bankMangel(bank('CC BY 4.0')), /CC BY 4\.0/);
  assert.match(bankMangel(bank('CC0 1.0 oder CC BY 4.0')), /keine freie/);
  assert.match(bankMangel(bank()), /fehlt/);
  assert.match(bankMangel('{'), /nicht lesbar/);
  assert.match(bankMangel(JSON.stringify({ datei: '../klang.wav', sha256: 'a'.repeat(64), lizenz: { name: 'CC0 1.0' } })), /Klangdatei/);
});

test('ein Benutzerpfad fällt auf, in jeder Schreibweise', () => {
  const fremd = 'C:' + B + 'Users' + B + 'niemand-anders';
  const finde = (text, konto = fremd) => benutzerpfade(Buffer.from(text), konto).length;
  for (const rot of [
    `C:${B}Users${B}erika${B}Documents`, `c:${B}${B}users${B}${B}erika${B}${B}x`, 'C:/Users/erika/x', '/home/erika/.cargo', '/Users/erika/Musik', `"C:${B}Users${B}Jörg"`,
    `Pfad C:${B}Users${B}Erika Muster${B}Musik`,
  ]) assert.ok(finde(rot) > 0, rot);
  for (const gut of [
    'C:/Users/…', 'C:/Users/...', `C:${B}Users${B}...${B}lied.wav`, '/home/runner/work/x', `C:${B}Users${B}runneradmin${B}.cargo`, '/Users/runner/x', `C:${B}Users${B}Public${B}Music`,
    'https://example.org/users/erika/x', '~/.local/share/dj-hades', `%LOCALAPPDATA%${B}DJ HADES`,
  ]) assert.deepEqual(benutzerpfade(Buffer.from(gut), fremd), [], gut);
  // Im Programm hängen Texte aneinander, und Windows schreibt sie mit zwei Bytes je Zeichen.
  const programm = (text, form) => Buffer.concat([Buffer.from([0, 1, 2]), Buffer.from(text, form)]);
  assert.deepEqual(benutzerpfade(programm('/Users//home/Paket enthält', 'utf8'), fremd), []);
  assert.equal(benutzerpfade(programm(`C:${B}Users${B}erika${B}quelle.rs`, 'utf16le'), fremd).length, 1);
  // Der eigene Ordner zählt auch, wo er nicht unter Users liegt.
  assert.equal(finde('liegt in D:/heim/erika/x', `D:${B}heim${B}erika`), 1);
});

// Sonst lehnt der Packer das Paket erst nach dem Bau ab.
test('in der Oberfläche steht kein Benutzerpfad', () => {
  const ui = fileURLToPath(new URL('../ui/', import.meta.url)), rot = [];
  for (const rel of readdirSync(ui, { recursive: true })) {
    if (statSync(join(ui, rel)).isFile()) for (const f of benutzerpfade(readFileSync(join(ui, rel)))) rot.push(`${rel}: ${f}`);
  }
  assert.deepEqual(rot, []);
});

test('ein Paketpfad bleibt im Paket', () => {
  for (const gut of ['ui/index.html', 'READ ME - LIES MICH.txt', 'a/Töne & Klänge.txt']) assert.equal(relativ(gut), gut);
  for (const rot of ['', '/ui', '../ui', 'ui/../x', 'ui//x', 'C:/x', `ui${B}x`]) assert.throws(() => relativ(rot), /Unsicher/, rot);
});

test('Namen mit Umlaut und Leerzeichen kommen heil an, als ZIP und als tar.gz', async () => {
  const namen = ['Töne & Klänge/größer ß.txt', 'READ ME - LIES MICH.txt', 'ünï code/Ähre.txt', 'leer.txt'], text = (n) => (n === 'leer.txt' ? '' : n.repeat(500));
  const fuelle = async (paket) => { for (const n of namen) { mkdirSync(join(paket, n, '..'), { recursive: true }); writeFileSync(join(paket, n), text(n)); } return {}; };
  for (const datei of ['DJ-HADES-probe.zip', 'DJ-HADES-probe.tar.gz']) {
    const aus = neu(), [{ archiv, bytes }] = await packen(aus, [[datei, fuelle]]);
    for (const n of namen) assert.equal(readFileSync(join(ausgepackt(archiv), n), 'utf8'), text(n));
    assert.ok(bytes < 5000, 'gepresst');
    assert.deepEqual(readdirSync(aus).sort(), [datei, 'SHA256SUMS.txt'], 'keine Reste');
    assert.equal(readFileSync(join(aus, 'SHA256SUMS.txt'), 'utf8'), `${sha(readFileSync(archiv))}  ${datei}\n`);
    await assert.rejects(packen(aus, [[datei, fuelle]]), /gibt es schon/);
  }
});

test('im tar.gz steht kein Name dessen, der packt', async () => {
  const [{ archiv }] = await packen(neu(), [['DJ-HADES-probe.tar.gz', async (p) => { writeFileSync(join(p, 'x'), 'x'); return {}; }]]);
  const { gunzipSync } = await import('node:zlib'); const kopf = gunzipSync(readFileSync(archiv));
  assert.equal(kopf.subarray(257, 262).toString(), 'ustar');
  assert.equal(kopf.subarray(265, 329).toString('latin1').replaceAll('\0', ''), '', 'Benutzer und Gruppe');
  assert.match(kopf.subarray(108, 124).toString('latin1'), /^0+[ \0]+0+[ \0]+$/, 'Nummern');
});

test('ein Benutzerpfad im Ordner bricht das Packen ab und lässt nichts liegen, auch nicht die Stufe davor', async () => {
  const aus = neu(), lege = (n, t) => async (p) => { writeFileSync(join(p, n), t); return {}; };
  await assert.rejects(packen(aus, [['DJ-HADES-a.zip', lege('gut.md', 'x')], ['DJ-HADES-b.zip', lege('x.md', 'siehe C:/Users/erika/x')]]), /Benutzerpfad im Paket:\nDJ HADES\/x\.md/);
  assert.deepEqual(readdirSync(aus), []);
});

test('das Klangpaket trägt genau die neun Bänke; jeder Mangel bricht ab', async () => {
  const quelle = attrappen((w) => { cpSync(join(w, 'blech'), join(w, 'chor'), { recursive: true }); writeFileSync(join(w, 'NICHT-LOESCHEN.txt'), 'x'); });
  const [{ archiv }] = await klaenge({ baenke: quelle, aus: neu() }), her = ausgepackt(archiv);
  assert.equal(basename(archiv), KLANGPAKET);
  assert.deepEqual(readdirSync(her), ['klangbaenke']);
  assert.deepEqual(readdirSync(join(her, 'klangbaenke')).sort(), BAENKE);
  assert.ok(existsSync(join(quelle, 'blech', 'klang.wav')), 'die Quelle bleibt');
  for (const [mangel, satz] of [
    [(w) => rmSync(join(w, 'orgel', 'LIZENZ.txt')), /orgel: LIZENZ\.txt fehlt/],
    [(w) => rmSync(join(w, 'geige'), { recursive: true }), /Klangbank fehlt: geige/],
    [(w) => writeFileSync(join(w, 'klavier', 'klang.wav'), 'anders'), /klavier: Der Klang passt nicht/],
    [(w) => writeFileSync(join(w, 'blech', 'notiz.docx'), 'x'), /Unerwartete Datei/],
    [(w) => writeFileSync(join(w, 'trompete', 'bank.json'), JSON.stringify({ lizenz: { name: 'CC BY 4.0' } })), /trompete: Lizenz/],
  ]) await assert.rejects(klaenge({ baenke: attrappen(mangel), aus: neu() }), satz);
});

test('aus denselben Bänken wird dieselbe Datei, gleich wann sie entstanden oder gelesen wurden', async () => {
  const pack = async (quelle) => sha(readFileSync((await klaenge({ baenke: quelle, aus: neu() }))[0].archiv));
  const quelle = attrappen(), erst = await pack(quelle);
  for (const b of BAENKE) utimesSync(join(quelle, b, 'klang.wav'), new Date(2020, 1, 2), new Date(2021, 3, 4));
  assert.equal(await pack(quelle), erst);
  assert.notEqual(await pack(attrappen((w) => writeFileSync(join(w, 'orgel', 'LIZENZ.txt'), 'CC0 1.0 Universal.'))), erst, 'ein Zeichen mehr ist eine andere Datei');
});

test('das Manifest stimmt mit den Dateien, sonst Abbruch', async () => {
  assert.equal((await pruefen(programmpaket())).dateien, 5);
  await assert.rejects(pruefen(programmpaket((p) => writeFileSync(join(p, 'ui/index.html'), 'v'))), /weicht vom Manifest ab: ui\/index\.html/);
  await assert.rejects(pruefen(programmpaket((p) => rmSync(join(p, 'hades-engine')))), /Datei fehlt: hades-engine/);
  await assert.rejects(pruefen(programmpaket((p) => writeFileSync(join(p, 'ui/neu.js'), 'v'))), /steht nicht im Manifest: ui\/neu\.js/);
});

test('ein Paket hat alles darin, das kleine nur das Programm, und keiner der Namen trägt eine Fassung', async () => {
  for (const [, name] of Object.values(ZIELE)) assert.match(name, /^(windows|mac|linux)(-intel|-arm)?$/);
  const paket = programmpaket(), baenke = attrappen(), [{ archiv }] = await klaenge({ baenke, aus: neu() }), summe = sha(readFileSync(archiv));
  // Die Bänke kommen aus ihrem Ordner oder aus dem fertigen Klangpaket.
  for (const o of [{ baenke }, { baenke: archiv, summe }]) {
    const aus = neu(), [klein, alles] = await programm({ paket, aus, seite: 'https://example.org/dj', ...o });
    assert.deepEqual(readdirSync(aus).sort(), ['DJ-HADES-windows-klein.zip', 'DJ-HADES-windows.zip', 'SHA256SUMS.txt']);
    const wenig = ausgepackt(klein.archiv), viel = ausgepackt(alles.archiv);
    assert.ok(!existsSync(join(wenig, 'klangbaenke')) && existsSync(join(wenig, 'ui', 'index.html')));
    assert.deepEqual(readdirSync(join(viel, 'klangbaenke')).sort(), BAENKE);
    assert.deepEqual(readFileSync(join(viel, 'manifest.json')), readFileSync(join(wenig, 'manifest.json')), 'dasselbe Programm');
    assert.equal((await pruefen(viel)).klangbaenke, true);
  }
  for (const [o, satz] of [
    [{ baenke: archiv, summe: 'a'.repeat(64) }, /nicht das erwartete Klangpaket/],
    [{ baenke: attrappen((w) => rmSync(join(w, 'geige'), { recursive: true })) }, /Klangbank fehlt: geige/],
  ]) { const aus = neu(); await assert.rejects(programm({ paket, aus, seite: 'x', ...o }), satz); assert.deepEqual(readdirSync(aus), [], 'auch das kleine liegt dann nicht da'); }
});

test('LIES MICH ist kurz, zweisprachig und nennt die Orte der Engine', () => {
  const text = lies('verteilung/READ ME - LIES MICH.txt'), zeilen = text.trimEnd().split('\n');
  assert.ok(zeilen.length <= 52, `${zeilen.length} Zeilen`); assert.ok(Math.max(...zeilen.map((z) => z.length)) <= 125, 'eine Zeile ist zu lang');
  for (const wort of ['{{SEITE}}', `%LOCALAPPDATA%${B}DJ HADES`, '~/Library/Application Support/DJ HADES', '~/.local/share/dj-hades', 'klangbaenke', KLANGPAKET, 'Trotzdem ausführen', 'Run anyway']) assert.ok(text.includes(wort), wort);
  const fertig = liesMich(text, 'https://example.org/dj', 'win32');
  assert.ok(!fertig.includes('{{') && fertig.includes('https://example.org/dj') && !/[^\r]\n/.test(fertig)); assert.ok(!liesMich(text, '', 'linux').includes('\r'));
});

test('eine einzige Mindestfassung für den Mac, und das Symbol trägt ein PNG', () => {
  const plist = /LSMinimumSystemVersion<\/key>\s*<string>([\d.]+)</.exec(lies('verteilung/mac/Info.plist'))?.[1];
  assert.equal(plist, '15.0'); assert.equal(/MACOSX_DEPLOYMENT_TARGET: "([\d.]+)"/.exec(lies('.github/workflows/bau.yml'))?.[1], plist);
  assert.ok(pngAusIco(readFileSync(join(STAMM, 'ui/bild/hades.ico'))).length > 1000);
  assert.throws(() => pngAusIco(Buffer.from([0, 0, 1, 0, 0, 0])), /kein PNG/);
});

test('der Bau auf GitHub startet von Hand oder bei einem Beitrag, liest nur und nagelt jede Aktion fest', () => {
  const yml = lies('.github/workflows/bau.yml');
  assert.match(yml, /\non:\n(?: {2}pull_request:\n)? {2}workflow_dispatch:\n/); assert.doesNotMatch(yml, /\n {2}(push|pull_request_\w+|schedule|release):/);
  assert.match(yml, /\npermissions:\n {2}contents: read\n/); assert.doesNotMatch(yml, /: write\b|secrets\./);
  const aktionen = [...yml.matchAll(/uses: (\S+)/g)].map((m) => m[1]); assert.ok(aktionen.length >= 5);
  for (const a of aktionen) assert.match(a, /^actions\/[\w-]+@[0-9a-f]{40}$/);
});
