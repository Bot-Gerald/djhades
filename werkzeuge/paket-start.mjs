// Startet ein fertiges Paket, wie es jemand bekommt: ausgepackt in einen fremden Ordner, ohne Ortsangaben, stumm und ohne Fenster.
//
// Es muss antworten, seine Oberfläche ausliefern, sein Manifest finden und genau die Klangbänke sehen, die in ihm stecken.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { closeSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';
import { setTimeout as warte } from 'node:timers/promises';
import { BAENKE, OBERSTER, auspacken } from './paket.mjs';

const ADRESSE = '127.0.0.1:7799', SEITE = `http://${ADRESSE}`;
if (!process.argv[2]) { console.error('Aufruf: node werkzeuge/paket-start.mjs <DJ-HADES-….zip, .tar.gz oder .dmg>'); process.exit(2); }
const archiv = resolve(process.argv[2]), klein = basename(archiv).includes('-klein.');
const ort = mkdtempSync(join(tmpdir(), 'dj-hades-start-')), paket = join(ort, 'paket'), leer = join(ort, 'leer'), heim = join(ort, 'heim');
for (const o of [paket, leer, heim]) mkdirSync(o);

/** Packt aus und nennt das Programm. */
function bereite() {
  if (!archiv.endsWith('.dmg')) {
    auspacken(archiv, paket);
    return join(paket, OBERSTER, process.platform === 'win32' ? 'DJ HADES.exe' : 'hades-engine');
  }
  const haengt = join(ort, 'dmg'), app = join(paket, 'DJ HADES.app'), ruf = (...w) => execFileSync(w[0], w.slice(1), { stdio: ['ignore', 'ignore', 'inherit'] });
  mkdirSync(haengt);
  ruf('hdiutil', 'attach', '-nobrowse', '-readonly', '-mountpoint', haengt, archiv);
  try { ruf('cp', '-R', join(haengt, 'DJ HADES.app'), paket); } finally { ruf('hdiutil', 'detach', haengt); }
  ruf('codesign', '--verify', '--strict', app);
  return join(app, 'Contents', 'MacOS', 'hades-engine');
}

let kind, ende, ausgabe = '';
try {
  const programm = bereite();
  const umgebung = Object.fromEntries(Object.entries(process.env).filter(([n]) => !/^(HADES_|XDG_(DATA|CONFIG)_HOME$)/.test(n)));
  Object.assign(umgebung, { HADES_ADDR: ADRESSE, HADES_STUMM: '1', HADES_FENSTER: '0', HOME: heim, USERPROFILE: heim, LOCALAPPDATA: heim });
  ausgabe = join(ort, 'ausgabe.txt');
  const griff = openSync(ausgabe, 'w');
  kind = spawn(programm, [], { cwd: leer, env: umgebung, stdio: ['ignore', griff, griff] });
  closeSync(griff);
  ende = new Promise((fertig) => { kind.once('exit', fertig); kind.once('error', fertig); });

  let laufzeit = null;
  for (let i = 0; i < 120 && !laufzeit; i++) {
    assert.equal(kind.exitCode, null, 'Das Programm endet gleich wieder.');
    laufzeit = await fetch(`${SEITE}/laufzeit`).then((r) => r.json(), () => warte(500));
  }
  assert.equal(laufzeit?.pid, kind.pid, 'Es antwortet nicht das Programm aus dem Paket.');
  assert.equal(laufzeit.legacy, false, 'Das Manifest neben der Oberfläche ist nicht gefunden.');
  assert.equal(laufzeit.runtimeManifest.engineVersion, laufzeit.engineVersion, 'Das Manifest nennt eine andere Fassung als das Programm.');

  const seite = await fetch(SEITE); assert.equal(seite.status, 200, 'Die Oberfläche fehlt.');
  const marke = JSON.parse(/id="hades-token"[^>]*>([^<]+)</.exec(await seite.text())[1]);
  const { baenke } = await (await fetch(`${SEITE}/klangbaenke?token=${encodeURIComponent(marke)}`)).json();
  assert.deepEqual(baenke.map((b) => b.kennung).sort(), BAENKE);
  for (const b of baenke) {
    assert.equal(b.zustand, klein ? 'fehlt' : 'ruht', `Klangbank ${b.name}: ${b.satz}`);
    // Der Satz über eine fehlende Bank schickt niemanden in das Programm hinein, sondern neben seine Daten.
    if (klein) assert.ok(b.satz.includes(heim), b.satz);
  }

  kind.kill();
  const wert = await ende;
  // Windows kennt das Zeichen zum Beenden nicht: Dort bricht kill() das Programm ab, und der Wert sagt nichts.
  if (process.platform !== 'win32') assert.equal(wert, 0, `Beendet endet das Programm mit ${wert}.`);
  assert.deepEqual(readdirSync(leer), [], 'Etwas landet im Arbeitsordner.');
  console.log(`${process.argv[2]}: startet, Fassung ${laufzeit.engineVersion}, ${klein ? 'ohne Klangbänke' : `${baenke.length} Klangbänke`}`);
} catch (e) {
  console.error(`${process.argv[2]}: ${e.message}`);
  if (ausgabe) console.error(readFileSync(ausgabe, 'utf8').split('\n').slice(-40).join('\n'));
  process.exitCode = 1;
} finally {
  kind?.kill();
  await ende; // ein laufendes Programm lässt sich unter Windows nicht löschen
  rmSync(ort, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 });
}
