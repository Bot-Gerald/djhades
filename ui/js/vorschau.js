/**
 * Native A/B-Dateien und ihre unveränderliche Herkunft. Nur Knöpfe und native
 * Audiosteuerung, keine eigene Zeiger-/Ziehgeste.
 */
import { projektRumpf } from './seq-projekt.js';

export function pruefeVorschau(manifest) {
  if (manifest?.fassung !== 1 || !Number.isSafeInteger(manifest.frames) || manifest.frames < 1 || manifest.abtastrate !== 48000) throw new Error('Kein gültiges Vorschaumanifest.');
  for (const side of ['a', 'b']) {
    if (typeof manifest[side]?.pfad !== 'string' || typeof manifest.auftrag?.[side]?.revision !== 'string') throw new Error('Datei oder Quellrevision fehlt.');
  }
  return manifest;
}

export function vergleichPosition(position, duration) {
  return Number.isFinite(position) ? Math.min(Math.max(0, position), Math.max(0, Number(duration) || 0)) : 0;
}

export function findeReview(project, id) {
  return (project?.extensions?.reviewRounds ?? []).filter(r => r.vorschau?.kennung === id).at(-1) ?? null;
}

export function nutzerurteil(project, id, text) {
  if (typeof text !== 'string' || !text.trim() || text.length > 2000) throw new Error('Ein Hörurteil mit 1 bis 2000 Zeichen fehlt.');
  const copy = structuredClone(project), round = findeReview(copy, id);
  if (!round) throw new Error('Die Reviewrunde ist nicht mehr vorhanden.');
  round.nutzerbewertung = { wortlaut: text.trim(), quelle: 'direkteNutzereingabe' };
  return copy;
}

export function brauchtZustimmung(vorab) {
  return !(Number.isSafeInteger(vorab?.verloren) && vorab.verloren === 0);
}

/** Der Satz vor dem Speichern: was der Trockenlauf vorhersagt. */
export function vorabSatz(vorab) {
  const verloren = Number.isSafeInteger(vorab?.verloren) ? `${vorab.verloren}` : 'unbekannt viele';
  const grund = typeof vorab?.bearbeitungGrund === 'string' ? ` (${vorab.bearbeitungGrund})` : '';
  return `Speichern löscht ${verloren} Rückgängig-Schritte dieses Projekts${grund}.`;
}

/** Der Satz nach dem Speichern: ob der Schritt zurückzunehmen ist (Quittung der Engine). */
export function quittungSatz(q) {
  if (q?.bearbeitung === 'gemerkt') return 'Dein Hörurteil wurde im Projekt gespeichert und ist rücknehmbar.';
  const grund = typeof q?.bearbeitungGrund === 'string' ? `: ${q.bearbeitungGrund}` : '';
  return `Dein Hörurteil wurde im Projekt gespeichert, aber nicht als Rückgängig-Schritt (${q?.bearbeitung ?? 'unbekannt'}${grund}).`;
}

function element(tag, text = '') { const node = document.createElement(tag); node.textContent = text; return node; }
function db(value) { return Number.isFinite(value) ? `${value.toFixed(2).replace('.', ',')} dBFS` : 'Stille / nicht messbar'; }

function diagramme(article, data) {
  article.append(element('h3', 'Hüllkurve · 20 ms, Spitze und RMS'));
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 640 160'); svg.setAttribute('role', 'img');
  svg.setAttribute('aria-label', 'Hüllkurve von −96 bis 0 dBFS, Zeit von links nach rechts');
  for (const [field, color] of [['spitzeDbfs', '#ffe29a'], ['rmsDbfs', '#8ad8ff']]) {
    const line = document.createElementNS(svg.namespaceURI, 'polyline');
    const envelope = data?.huellkurve ?? [];
    line.setAttribute('points', envelope.map((p, i) => `${i * 640 / Math.max(1, envelope.length - 1)},${160 - (Math.max(-96, p[field] ?? -96) + 96) / 96 * 160}`).join(' '));
    line.setAttribute('fill', 'none'); line.setAttribute('stroke', color); line.setAttribute('stroke-width', '2'); svg.append(line);
  }
  article.append(svg, element('p', 'Gelb: Spitze · Blau: RMS · links Anfang, rechts Ende · unten −96, oben 0 dBFS'));
  article.append(element('h3', 'Spektrum · logarithmisch 20 Hz bis 24 kHz'));
  const canvas = element('canvas'); canvas.width = 64; canvas.height = 32;
  canvas.setAttribute('role', 'img'); canvas.setAttribute('aria-label', 'Spektrum: Zeit nach rechts, Frequenz nach oben. Heller heißt stärker, −96 bis 0 dB.');
  const context = canvas.getContext('2d'), values = data?.spektrum?.bytes ?? [];
  for (let x = 0; x < 64; x++) for (let y = 0; y < 32; y++) {
    const value = values[x * 32 + y] ?? 0;
    context.fillStyle = `rgb(${value}, ${Math.round(value * .85)}, ${Math.round(value * .4)})`;
    context.fillRect(x, 31 - y, 1, 1);
  }
  article.append(canvas);
}

async function start() {
  const query = new URLSearchParams(location.search), id = query.get('kennung');
  let projectName = query.get('projekt');
  const status = document.getElementById('stand');
  const access = JSON.parse(document.getElementById('hades-token').textContent);
  async function request(path, options) {
    const response = await fetch(path + (path.includes('?') ? '&' : '?') + new URLSearchParams({token: access}), options);
    if (!response.ok) throw new Error(await response.text());
    return response;
  }
  const response = await request('/exporte/vorschau?' + new URLSearchParams({kennung: id ?? ''}));
  const manifest = pruefeVorschau(await response.json());
  status.textContent = `${manifest.kennung} · ${manifest.frames} Frames · ${(manifest.frames / manifest.abtastrate).toFixed(3).replace('.', ',')} s · Pegelabgleich: ${manifest.pegelabgleich.verfahren}`;
  document.getElementById('bereich').textContent = `Musterzeit ${manifest.start.tick} bis ${manifest.end.tick} Ticks, 960 je Viertel. Ausklang ${manifest.auftrag.ausklangMs} ms. Beide Dateien beginnen am selben Quellpunkt.`;
  document.getElementById('signalweg').textContent = manifest.signalweg;
  for (const side of ['a', 'b']) {
    const article = element('article'), source = manifest.auftrag[side], data = manifest[side];
    article.append(element('h2', side === 'a' ? 'A · Referenz' : 'B · Kandidat'));
    article.append(element('p', `${source.projekt} · Muster ${source.muster} · Revision ${source.revision}`));
    article.append(element('p', `Spuren: ${source.spuren?.join(', ') || 'alle'} · Noten: ${source.noten?.join(', ') || 'alle der Auswahl'}`));
    const dl = element('dl');
    for (const [label, value] of [['RMS roh', db(data.roh.rmsDbfs)], ['RMS Vergleich', db(data.abgeglichen.rmsDbfs)], ['Spitze Vergleich', db(data.abgeglichen.spitzeDbfs)], ['Absenkung', `${data.gainDb?.toFixed(2).replace('.', ',') ?? '0'} dB`], ['Erster Einsatz', data.roh.einsatzFrame == null ? 'nicht messbar' : `${data.roh.einsatzFrame} Frames`]]) dl.append(element('dt', label), element('dd', value));
    article.append(dl); diagramme(article, data.abgeglichen);
    const link = element('a', `${side.toUpperCase()} als WAV speichern`);
    link.href = '/exporte/datei?' + new URLSearchParams({pfad: data.pfad, token: access}); link.download = `${id}-${side}.wav`;
    article.append(link); document.getElementById('seiten').append(article);
  }
  const audio = document.getElementById('audio'); let selected = null, sequence = 0, pendingPosition = null, resumeAfterLoad = false;
  async function choose(side) {
    if (selected === side) return;
    const position = pendingPosition ?? audio.currentTime;
    resumeAfterLoad = pendingPosition !== null ? resumeAfterLoad : !audio.paused;
    pendingPosition = position;
    const ownSequence = ++sequence;
    audio.pause(); selected = side;
    for (const s of ['a', 'b']) document.getElementById(`waehle-${s}`).setAttribute('aria-pressed', String(s === side));
    audio.src = '/exporte/datei?' + new URLSearchParams({pfad: manifest[side].pfad, token: access});
    audio.onloadedmetadata = async () => {
      if (ownSequence !== sequence) return;
      audio.currentTime = vergleichPosition(pendingPosition ?? position, audio.duration);
      pendingPosition = null;
      if (resumeAfterLoad) { try { await audio.play(); } catch (error) { status.textContent = error.message; } }
    };
    audio.load();
  }
  for (const s of ['a', 'b']) document.getElementById(`waehle-${s}`).addEventListener('click', () => choose(s));
  document.getElementById('anfang').addEventListener('click', () => { if (pendingPosition !== null) pendingPosition = 0; audio.currentTime = 0; });
  audio.addEventListener('error', () => { status.textContent = 'Audiodatei konnte nicht geladen werden. Vorschau neu laden und Dateibeleg prüfen.'; });
  await choose('a');
  if (!projectName) return;
  async function loadReview() {
    const response = await request('/projekt?' + new URLSearchParams({name: projectName, format: 'kanonisch'}));
    return {project: await response.json(), revision: response.headers.get('x-hades-revision')};
  }
  let reviewState = await loadReview();
  const round = findeReview(reviewState.project, id); if (!round) return;
  document.getElementById('review').hidden = false;
  document.getElementById('frage').textContent = round.frage;
  document.getElementById('umfang').textContent = round.umfang;
  document.getElementById('befund').textContent = round.antwort?.text ?? 'Die Frage ist noch offen. Ein Hörurteil kann bereits gespeichert werden.';
  document.getElementById('bewertung').value = round.nutzerbewertung?.wortlaut ?? '';
  // Löscht es Schritte, sagt sie es und speichert erst beim zweiten Druck mit demselben Text;
  // danach nennt sie, ob der Schritt rücknehmbar ist.
  let zugestimmt = null;
  document.getElementById('bewertung-form').addEventListener('submit', async event => {
    event.preventDefault(); const button = event.submitter; if (button) button.disabled = true;
    const notice = document.getElementById('review-stand');
    try {
      if (!reviewState.revision) throw new Error('Dateirevision fehlt; nichts gespeichert.');
      const changed = nutzerurteil(reviewState.project, id, document.getElementById('bewertung').value), body = projektRumpf(changed);
      if (new TextEncoder().encode(body).length > 16 * 1024 * 1024) throw new Error('Projekt bleibt auch kompakt größer als 16 MiB. Das Hörurteil wurde nicht gespeichert; dein Text bleibt im Feld.');
      const probe = await request('/projekt?' + new URLSearchParams({name: projectName, format: 'kanonisch', trocken: '1'}), {method: 'PUT', headers: {'Content-Type': 'application/json'}, body});
      const vorab = await probe.json();
      if (brauchtZustimmung(vorab) && zugestimmt !== body) {
        zugestimmt = body;
        notice.textContent = `${vorabSatz(vorab)} Zum Speichern noch einmal „Hörurteil im Projekt speichern“ drücken.`;
        return;
      }
      zugestimmt = null;
      const saved = await request('/projekt?' + new URLSearchParams({name: projectName, format: 'kanonisch', erwartet: reviewState.revision}), {method: 'PUT', headers: {'Content-Type': 'application/json'}, body});
      const confirmation = await saved.json();
      if (typeof confirmation.projekt === 'string') {
        projectName = confirmation.projekt;
        query.set('projekt', projectName); history.replaceState(null, '', '?' + query);
      }
      reviewState = await loadReview(); notice.textContent = quittungSatz(confirmation);
    } catch (error) { zugestimmt = null; notice.textContent = `${error.message} Bitte neu laden; dein Text bleibt im Feld.`; }
    finally { if (button) button.disabled = false; }
  });
}

if (typeof document !== 'undefined') start().catch(error => { document.getElementById('stand').textContent = `Vorschau nicht verfügbar: ${error.message}`; });
