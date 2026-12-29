/** Exportfamilie: eine musikalische Fassung, mehrere ausdrücklich zugeordnete Dateiformate. */
import { fokusParken } from './fokus-parken.js';

export function familienAdresse(kopieAdresse) {
  return String(kopieAdresse ?? '').replace('/exporte/datei?', '/exporte/familie?');
}

export function pruefungText(p) {
  if (!p?.dekodiert) return 'Vollständige Dekodierprobe fehlt';
  const ende = p.endstilleFrames / p.abtastrate;
  const stereo = stereoHinweis(p.stereo);
  return `Vollständig dekodiert · Sample-Peak ${Number(p.samplePeakDbfs).toFixed(1)} dBFS · True-Peak ${Number(p.truePeakDbtp).toFixed(1)} dBTP · ${ende.toFixed(3)} s Endstille (≤ ${p.stilleSchwelleDbfs} dBFS)`
    + (p.ganzStill ? ' · gesamte Datei still' : ende === 0 ? ' · am Dateiende noch Signal; Ausklang prüfen' : '')
    + (stereo ? ` · ${stereo}` : '');
}

/**
 * Was die Endprüfung über die Kanäle der fertigen Datei sagt. Ein Hinweis, keine
 * Warnung: Dual-Mono ist gültiges Zweikanalaudio, nur ohne seitliche Breite. Ein
 * je Kanal gedithertes Dual-Mono heisst „praktisch mono“, nicht „Stereo“ — die
 * Wandlung täuscht keine Räumlichkeit vor.
 */
export function stereoHinweis(s) {
  if (!s || typeof s.kanalbild !== 'string') return '';
  const zahl = typeof s.seiteDb === 'number' && Number.isFinite(s.seiteDb);
  const seite = zahl ? `Seite ${Math.abs(s.seiteDb).toFixed(0)} dB ${s.seiteDb <= 0 ? 'unter' : 'über'} der Mitte` : '';
  switch (s.kanalbild) {
    case 'dualMono': return 'Dual-Mono: beide Kanäle gleich, keine seitliche Breite';
    case 'fastMono': return zahl ? `praktisch mono (${seite})` : 'praktisch mono (Seite unter der Hörgrenze)';
    case 'nurLinks': return 'einseitig: nur links trägt Signal';
    case 'nurRechts': return 'einseitig: nur rechts trägt Signal';
    case 'gegenphasig': return 'gegenphasig: die Monosumme löscht aus';
    case 'stereo': return zahl ? `Stereo (${seite})` : 'Stereo';
    case 'einKanal': return 'ein Kanal (Mono-Datei)';
    default: return '';
  }
}

const ROLLEN = {masterWav: 'Master-WAV', hoerMp3: 'Hör-MP3', uploadKopie: 'Upload-Kopie'};

export function familienText(f) {
  if (f?.schema !== 1 || !Array.isArray(f.dateien) || !f.dateien.length) return 'Kein bestätigtes Familienmanifest';
  return `Musikalische Fassung: ${f.musikalischeFassung}\n` + f.dateien.map(d =>
    `${ROLLEN[d.rolle] ?? d.rolle}: ${d.pfad}` + (d.abgeleitetVon ? ` · abgeleitet von Master ${d.abgeleitetVon}` : '')
    + ` · ${d.zuordnung}`).join('\n');
}

export function baueExportfamilie(d, kopieAdresse) {
  const box = document.createElement('details');
  box.className = 'export-kopie';
  Object.assign(box.style, {display: 'block', minWidth: '0'});
  box.dataset.exportFamilie = 'true';
  const titel = document.createElement('summary');
  titel.textContent = 'Masterfamilie · Hör-MP3 und Upload-Kopie zuordnen';
  const erklaerung = document.createElement('p');
  erklaerung.textContent = 'Formatkopien gehören zur selben musikalischen Fassung. MP3 extern erzeugen und in einen Exportordner legen. Dauer und Kanäle werden geprüft: MP3 mit höchstens 50 ms Abweichung für Encoder-Verzögerung, verlustfrei mit höchstens einem Frame Rundung. Die Herkunft bestätigen Sie selbst; musikalische Identität wird nicht automatisch erkannt.';
  const stand = document.createElement('p');
  stand.setAttribute('role', 'status');
  Object.assign(stand.style, {whiteSpace: 'pre-wrap', overflowWrap: 'anywhere'});
  const pfadLabel = document.createElement('label');
  pfadLabel.textContent = 'Vollständiger Dateipfad der Ableitung ';
  const pfad = document.createElement('input'); pfad.type = 'text';
  pfad.style.maxWidth = '100%';
  pfad.setAttribute('aria-label', 'Vollständiger Dateipfad der extern erzeugten Ableitung');
  pfadLabel.append(pfad);
  const rolleLabel = document.createElement('label'); rolleLabel.textContent = ' Rolle ';
  const rolle = document.createElement('select');
  for (const wert of ['hoerMp3', 'uploadKopie']) {
    const option = document.createElement('option'); option.value = wert; option.textContent = ROLLEN[wert]; rolle.append(option);
  }
  rolleLabel.append(rolle);
  const bestaetigung = document.createElement('label');
  const ja = document.createElement('input'); ja.type = 'checkbox';
  bestaetigung.append(ja, ' Ich habe diese Datei aus dieser Master-WAV erzeugt.');
  const knopf = document.createElement('button'); knopf.type = 'button';
  knopf.className = 'knopf knopf-still knopf-schmal'; knopf.textContent = 'Ableitung prüfen und zuordnen';
  const adresse = familienAdresse(kopieAdresse);
  let familie = null, busy = false;
  const frische = () => { knopf.disabled = busy || !familie || !ja.checked || !pfad.value.trim(); };
  pfad.addEventListener('input', frische); ja.addEventListener('change', frische);
  async function anfrage(body) {
    busy = true; frische(); stand.textContent = 'Dateien werden vollständig geprüft …';
    try {
      const antwort = await fetch(adresse, body ? {
        method: 'POST', cache: 'no-store', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(body),
      } : {cache: 'no-store'});
      if (!antwort.ok) throw Error(await antwort.text());
      familie = await antwort.json();
      stand.textContent = familienText(familie) + `\nManifest: ${d.pfad}.familie.json`;
      if (body) { pfad.value = ''; ja.checked = false; }
    } catch (e) {
      familie = null;
      stand.textContent = `Familie nicht bestätigt: ${e.message}. Zum erneuten Lesen die Klappe schließen und öffnen.`;
    } finally { busy = false; frische(); }
  }
  box.addEventListener('toggle', () => { if (box.open && !busy) void anfrage(); });
  knopf.addEventListener('click', () => {
    if (knopf.disabled) return;
    // Der Knopf sperrt sich während der Prüfung; den Fokus hält solange die Klappe
    // statt <body>.
    const zurueck = fokusParken(knopf, box);
    void anfrage({revision: familie.revision, pfad: pfad.value.trim(), rolle: rolle.value, bestaetigt: ja.checked}).finally(zurueck);
  });
  box.append(titel, erklaerung, stand, pfadLabel, rolleLabel, bestaetigung, knopf);
  frische();
  return box;
}
