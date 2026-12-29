// Der Dolmetscher: Jeder Text hat sein Englisch, die Regeln treffen, und auf Deutsch geschieht nichts.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { ernte } from './sprache/ernte.mjs';
import { lies } from './sprache/bauen.mjs';
import { lade } from './sprache/dolmetscher.mjs';

const buch = lies(), offen = (texte) => texte.filter((e) => !(e.de in buch)).map((e) => `${e.de.slice(0, 90)} (${e.wo[0]})`);

test('jeder lesbare Text aus Oberfläche, Engine und Startprojekten steht im Wörterbuch', () => {
  const texte = ernte(); assert.ok(texte.length > 12000, `nur ${texte.length} Texte geerntet`);
  assert.deepEqual(offen(texte), [], 'nachtragen: node werkzeuge/sprache/bauen.mjs --setze <datei.json>');
  assert.equal(offen([{ de: 'Ein Satz, den noch niemand übersetzt hat', wo: ['hier:1'] }]).length, 1, 'Gegenprobe');
});

test('jede Lücke im Englischen hat ein Gegenstück im Deutschen', () => {
  const schief = (de, en) => { const n = de.split('{}').length - 1, frei = (en.match(/\{\}/g) ?? []).length, nummern = [...en.matchAll(/\{(\d+)\}/g)].map((m) => +m[1]); return frei > n || nummern.some((k) => k < 1 || k > n) || (/\{s\}|\{[^{}]*\|/.test(en) && !n); };
  assert.deepEqual(Object.entries(buch).filter(([de, en]) => en && schief(de, en)).map(([de]) => de.slice(0, 90)), []);
  assert.ok(schief('{} Noten', '{2} notes') && schief('Noten', '{} notes'), 'Gegenprobe');
});

test('das Englische ist englisch', () => {
  const deutsch = (en) => /[äöüß„]|\b(?:nicht|oder|wird|sind|ohne|noch|keine?|deine?|eine[mnr]?)\b/i.test(en.replace(/“[^”]*”|`[^`]*`/g, ''));
  const rest = Object.entries(buch).filter(([de, en]) => en && en !== de && !/^\W*\w+\W*$/.test(en) && deutsch(en) && !/[{};=]|vec|\/\//.test(de.replace(/\{\}/g, ''))).map(([, en]) => en.slice(0, 110));
  assert.ok(rest.length <= 25, `${rest.length} Einträge tragen noch deutsche Wörter:\n${rest.join('\n')}`); // Kennungen der Engine („erlaubt sind lesen oder …“) bleiben
  assert.ok(deutsch('This is nicht English'), 'Gegenprobe');
});

test('auf Deutsch fasst er nichts an, ohne Wahl gilt die Sprache des Rechners', () => {
  const de = lade({ sprache: 'de' }); assert.equal(de.api.sprache, 'de'); assert.equal(de.text('Halten'), 'Halten');
  const k = de.fenster.document.createTextNode('Halten'); assert.equal(k._data, 'Halten');
  assert.equal(lade({ wahl: null, rechner: 'de-AT' }).api.sprache, 'de'); assert.equal(lade({ wahl: null, rechner: 'fr-FR' }).api.sprache, 'en');
  assert.equal(lade({ wahl: 'de', rechner: 'en-US' }).api.sprache, 'de');
});

test('der Schirm zeigt Englisch, das Programm liest Deutsch', () => {
  const { fenster } = lade(), e = new fenster.HTMLElement('BUTTON');
  e.textContent = 'Einfrieren'; assert.equal(e.kinder[0]._data, 'Freeze'); assert.equal(e.textContent, 'Einfrieren');
  e.setAttribute('aria-label', 'Einfrieren'); assert.equal(e.merkmale.get('aria-label'), 'Freeze'); assert.equal(e.getAttribute('aria-label'), 'Einfrieren');
  e.setAttribute('data-wort', 'Einfrieren'); assert.equal(e.merkmale.get('data-wort'), 'Einfrieren', 'Merkmale, an denen das Programm etwas erkennt, bleiben');
  const f = new fenster.HTMLInputElement('INPUT'); f.type = 'text'; f.value = '0,90'; assert.equal(f._value, '0.90'); assert.equal(f.value, '0,90'); f._value = '1.25'; assert.equal(f.value, '1.25');
});

test('Zahlen, Mehrzahl, Namen, zusammengesetzte Sätze und zwei Bedeutungen', () => {
  const { text } = lade({ buch: { '{} Note{}': '{1} note{s}', '{} von {} Spuren': '{} of {} tracks', '{} {|}': '{}', 'Spur „{}“ gesichert': 'Track “{}” saved', 'Halten': 'Sustain', 'Halten\u2060': 'Hold', 'Tom hoch': 'High tom', 'Abklingen': 'Decay', 'Raum': 'Reverb', 'Bass': '', ' auf Vorgabe': ' set to default', ', in der Leiter': ', in the scale',
    'Fläche': 'Pad', 'Erste Zeile': 'First line', 'Zweite Zeile': 'Second line', '{} ausblenden': 'Hide {}', 'Mixer': '', 'Eine Zeile, zwei Umbrüche': 'One line, two breaks' } });
  for (const [de, en] of [['1 Note', '1 note'], ['12 Noten', '12 notes'], ['3 von 1.024 Spuren', '3 of 1,024 tracks'], ['Spur „Fläche“ gesichert', 'Track “Fläche” saved'], ['Halten', 'Sustain'], ['Halten\u2060', 'Hold'], ['Tom hoch Abklingen', 'High tom Decay'], ['Raum auf Vorgabe', 'Reverb set to default'],
    ['C, in der Leiter', 'C, in the scale'], ['−3,5 dB', '−3.5 dB'], ['+2 HT', '+2 st'], ['Bass', 'Bass'], ['Erste Zeile\nZweite Zeile', 'First line\nSecond line'], ['Eine Zeile,\n   zwei Umbrüche', 'One line, two breaks'], ['Mixer ausblenden', 'Hide Mixer'], ['Phlegethon Fläche', 'Phlegethon Pad'], ['C2 bis G4', 'C2 to G4'], ['Raum: 0,25 s', 'Reverb: 0.25 s'], ['12:30', '12:30'], ['v1.2.3', 'v1.2.3']]) assert.equal(text(de), en, de);
});

test('zusammengesetzte Sätze: Was der Quelltext aus Stücken baut, kommt ganz englisch heraus', () => {
  const r = spawnSync(process.execPath, ['--expose-internals', '--no-warnings', fileURLToPath(new URL('./sprache/satzbau.mjs', import.meta.url))], { encoding: 'utf8', maxBuffer: 1 << 26 });
  assert.equal(r.status, 0, r.stderr); const { geprueft, rest } = JSON.parse(r.stdout);
  assert.ok(geprueft > 3000, `nur ${geprueft} Sätze gebaut`); assert.deepEqual(rest, [], 'nachtragen, am besten als ganzen Satz mit {} für die Lücken');
});

test('laufende Anzeigen: Der kurze Weg über die Form sagt dasselbe wie der lange', () => {
  const kurz = lade({ liste: false }).text, lang = lade().text, zahl = (i, n) => (i / n).toFixed(1).replace('.', ',');
  for (let i = 0; i < 40; i += 1) for (const t of [`Takt ${i} von 168 · ${zahl(i, 7)} s · Muster 3`, `${i} Noten gewählt`, `Pegel −${zahl(i, 2)} dB`, `${i} Clips auf ${i % 7} Spuren, Takt ${i}`, `Eine Spur — ${i}. Zum Vergleichen auf 2 oder 3 stellen.`, `${zahl(i, 3)} %`]) assert.equal(kurz(t), lang(t), t);
});

test('Fälle, an denen er sich einmal verschluckt hat', () => {
  const { text } = lade(), kurz = lade({ liste: false }).text;
  for (const [de, en] of [
    ['Der neue Satz liegt im Muster. Das Muster hat jetzt 4 Takte. Zweimal Strg + Z holt den vorigen.', 'The new phrase is in the pattern. The pattern now has 4 bars. Press Ctrl + Z twice to bring back the previous one.'],
    ['Zeitbereich geleert: 3 Clips weg, die Zeit bleibt — 5 Abschnitte bleiben liegen (erst auflösen)', 'Time range cleared: 3 clips removed, the time stays — 5 sections left in place (ungroup first)'],
    ['1 nicht dargestellter Clip', '1 hidden clip'], ['Aus dem Datenordner geholt: 3 Layouts und die Pinnwand.', 'Loaded from the data folder: 3 layouts and the pinboard.'],
    ['4,125 s', '4.125 s'], ['1.234,5 kB', '1,234.5 kB'], ['44.100 Hz', '44,100 Hz'], ['3.2 · 4,125 s · #198000', '3.2 · 4.125 s · #198000'],
    ['„Acid – Nacht“ löschen?', 'Delete “Acid – Nacht”?'], ['Herkunft von „Nacht“: Das Dokument nennt keine Paketherkunft.', 'Origin of “Nacht”: The document names no package origin.'], ['Hell markieren', 'Select Hell'],
    ['120 MB löschen', 'Delete 120 MB'], ['# · Spur 3', '# · track 3'], ['statt Kick, hieß Zorp', 'instead of Kick, was called Zorp'], [' · klingt 9A (+1 Halbton)', ' · sounds as 9A (+1 semitone)'], ['Charon 0,90', 'Charon 0.90'],
    ['3 Noten entfernt', '3 notes removed'], ['Zorp / ein Muster', 'Zorp / a pattern'], ['Bewertung: 3 von 5', 'Rating: 3 of 5']]) { assert.equal(text(de), en); assert.equal(kurz(de), en, 'auf dem kurzen Weg'); }
  assert.doesNotMatch(text('Bewertung: 3 von 10'), /of 5/, 'eine feste Zahl im Satz gilt nur für diese Zahl');
  kurz('Pult „Loop 128“ gesichert.'); assert.equal(kurz('Pult „Loop 127,5“ gesichert.'), 'Setup “Loop 127,5” saved.', 'ein Name bleibt, egal was vorher kam');
});

test('Namen des Nutzers bleiben, wie sie sind', () => {
  // Die Bibliothek baut Namen und Messwörter mit derselben Zelle: „Raster“ in der Spalte Analyse ist kein Name.
  assert.match(readFileSync(new URL('../ui/js/index.js', import.meta.url), 'utf8'), /textzelle\('analyse', [^\n]*, false\)/);
  assert.match(readFileSync(new URL('../ui/js/bib-seite.js', import.meta.url), 'utf8'), /!\/\^ordner:\(\?:dazu\|erst\)\$\//, 'die Knöpfe unter den Ordnern sind keine Ordner');
  const { fenster } = lade(), e = new fenster.HTMLElement('SPAN'), f = new fenster.HTMLElement('SPAN');
  e.hadesName = true; e.textContent = 'Hell'; assert.equal(e.kinder[0]._data, 'Hell'); f.textContent = 'Hell'; assert.equal(f.kinder[0]._data, 'Light', 'Gegenprobe');
});
