import { paketAuftraege, paketBytes } from './projekt-paket.js';
import { token } from './websocket.js';

/**
 * Liest das kanonische Dokument eines Projekts. Die Herkunft eines Paketimports steht nur dort; die 201-Quittung von
 * `/projekt-paket/oeffnen` nennt nur Name und Revision.
 */
async function leseKanonisch(name) {
  const r = await fetch('/projekt?name=' + encodeURIComponent(name) + '&format=kanonisch&token=' + encodeURIComponent(token()));
  if (!r.ok) throw Error('HTTP ' + r.status);
  return r.json();
}

/** Die Projektkarte bleibt der Ort für Ablage. Kopieren läuft nur auf ausdrücklichen Auftrag. */
export function ruesteProjektPaket({ karte, frage, sichern, stand, oeffnen, dokument = leseKanonisch }) {
  if (!karte || karte.querySelector('#projekt-paket')) return null;
  const baue = (tag, id, text, klasse) => {
    const e = document.createElement(tag);
    if (id) e.id = id;
    if (text) e.textContent = text;
    if (klasse) e.className = klasse;
    return e;
  };
  const kasten = baue('details', 'projekt-paket', '', 'projekt-paket');
  const titel = baue('summary', null, 'Projekt mit Medien mitnehmen');
  const inhalt = baue('div', null, '', 'projekt-paket-inhalt');
  const hinweis = baue('p', null, 'Erstellt einen Paketordner bei der Engine. Diesen ganzen Ordner kannst du anschließend verschieben.', 'karte-hinweis');
  const feld = (id, name, platzhalter = '') => {
    const label = baue('label', null, name, 'projekt-paket-feld');
    const eingabe = baue('input', id, '', 'feld');
    eingabe.type = 'text'; eingabe.autocomplete = 'off'; eingabe.spellcheck = false;
    eingabe.placeholder = platzhalter; label.append(eingabe);
    return { label, eingabe };
  };
  const knopf = (id, text) => { const e = baue('button', id, text, 'knopf knopf-still knopf-schmal'); e.type = 'button'; return e; };
  const paket = feld('projekt-paket-name', 'Paketname', 'Zum Beispiel Mein Set'); paket.eingabe.maxLength = 64;
  const vorbereiten = knopf('projekt-paket-vorbereiten', '1 · Projekt und Quellen prüfen');
  const plan = baue('p', 'projekt-paket-plan', '', 'karte-hinweis');
  const medien = baue('details', 'projekt-paket-medien'); medien.hidden = true;
  const medienTitel = baue('summary', null, 'Enthaltene Medien');
  const medienListe = baue('ul', 'projekt-paket-medien-liste'); medien.append(medienTitel, medienListe);
  const kopieren = knopf('projekt-paket-kopieren', '2 · Paket kopieren');
  const fortschritt = baue('progress', 'projekt-paket-fortschritt');
  fortschritt.setAttribute('aria-label', 'Kopierte Medien'); fortschritt.hidden = true;
  const fortschrittText = baue('span', 'projekt-paket-fortschritt-text', '', 'karte-hinweis');
  const abbrechen = knopf('projekt-paket-abbrechen', 'Kopieren abbrechen'); abbrechen.hidden = true;
  const pruefen = knopf('projekt-paket-pruefen', 'Auftragsstatus erneut prüfen'); pruefen.hidden = true;
  const aktionen = baue('div', null, '', 'projekt-paket-aktionen'); aktionen.append(kopieren, abbrechen, pruefen);
  const ergebnis = feld('projekt-paket-ordner', 'Fertiger Paketordner'); ergebnis.eingabe.readOnly = true; ergebnis.label.hidden = true;
  const importTitel = baue('h3', null, 'Paketordner öffnen', 'eq-name');
  const importHinweis = baue('p', null, 'Den vollständigen Paketordner zuerst in deinen Musikordner auf diesem Computer kopieren und seinen Pfad hier angeben. Die Medien werden geprüft und ein eigenständiges Projekt wird angelegt.', 'karte-hinweis');
  const pfad = feld('projekt-paket-pfad', 'Paketordner', 'Pfad des Paketordners');
  const name = feld('projekt-paket-projekt', 'Neuer Projektname', 'Zum Beispiel Mein Set Kopie'); name.eingabe.maxLength = 64;
  const oeffnenKnopf = knopf('projekt-paket-oeffnen', 'Als neues Projekt öffnen');
  const meldung = baue('p', 'projekt-paket-stand', '', 'karte-hinweis'); meldung.setAttribute('role', 'status'); meldung.setAttribute('aria-live', 'polite');
  // Nach einer bestätigten Anlage nennt das Importbild die Herkunft aus dem Dokument selbst.
  const herkunft = baue('div', 'projekt-paket-herkunft', '', 'projekt-paket-herkunft');
  herkunft.setAttribute('role', 'group'); herkunft.setAttribute('aria-label', 'Herkunft des Imports'); herkunft.hidden = true;
  inhalt.append(hinweis, paket.label, vorbereiten, plan, medien, aktionen, fortschritt, fortschrittText, ergebnis.label, importTitel, importHinweis, pfad.label, name.label, oeffnenKnopf, herkunft, meldung);
  kasten.append(titel, inhalt);
  const datei = karte.querySelector('.schnitt-datei');
  if (datei) datei.before(kasten); else karte.append(kasten);
  let vorherigerPlan = null, herkunftNr = 0;
  async function zeigeHerkunft(name, paketPfad) {
    const nr = ++herkunftNr;
    let art = 'fehler', satz = '', quellen = [], projektId = '', hash = '';
    try {
      const o = (await dokument(name))?.extensions?.packageOrigin;
      if (!o || typeof o !== 'object') { art = 'fehlt'; satz = 'Herkunft von „' + name + '“: Das Dokument nennt keine Paketherkunft.'; }
      else {
        art = 'dokument'; quellen = Array.isArray(o.sources) ? o.sources : [];
        projektId = String(o.projectId ?? ''); hash = String(o.projectHash ?? '');
        satz = 'Herkunft von „' + name + '“: Paketordner ' + paketPfad + ' · Originalprojekt ' + (projektId || 'unbekannt')
          + ' · Projektstand ' + (hash ? hash.slice(0, 12) + '…' : 'unbekannt') + ' · ' + quellen.length
          + (quellen.length === 1 ? ' Quelle' : ' Quellen') + ' mit neuer Importkennung.';
      }
    } catch (e) { satz = 'Herkunft von „' + name + '“ nicht lesbar: ' + (e.message || String(e)); }
    if (nr !== herkunftNr) return;
    const zeile = baue('p', null, satz, 'karte-hinweis'); if (hash) zeile.title = 'Projektstand ' + hash;
    const teile = [zeile];
    if (quellen.length) {
      const liste = baue('details'); liste.append(baue('summary', null, 'Quellkennungen (' + quellen.length + ')'));
      const ul = baue('ul'); ul.replaceChildren(...quellen.map(q => baue('li', null, String(q?.sourceId ?? '?') + ' → ' + String(q?.importedSourceId ?? '?'))));
      liste.append(ul); teile.push(liste);
    }
    herkunft.replaceChildren(...teile); herkunft.dataset.herkunft = art; herkunft.dataset.projektId = projektId; herkunft.hidden = false;
  }
  // Jeder Importversuch leert die alte Herkunft; nur ein bestätigtes 201 mit Projektnamen zeigt eine neue.
  const frageMitHerkunft = async (aktion, werte) => {
    if (aktion !== 'oeffnen') return frage(aktion, werte);
    herkunftNr++; herkunft.hidden = true; herkunft.replaceChildren(); herkunft.dataset.herkunft = ''; herkunft.dataset.projektId = '';
    const r = await frage(aktion, werte);
    if (r?.code === 201 && typeof r.daten?.projekt === 'string') void zeigeHerkunft(r.daten.projekt, String(werte?.pfad ?? ''));
    return r;
  };
  const steuerung = paketAuftraege({ frage: frageMitHerkunft, sichern, stand, oeffnen, beiStand: zeichne });
  function zeichne(b) {
    const laufend = !!b.job && !['fertig', 'abgebrochen', 'fehler'].includes(b.job.phase);
    const gesperrt = b.beschaeftigt || laufend || b.unklar;
    vorbereiten.disabled = gesperrt;
    paket.eingabe.disabled = gesperrt;
    kopieren.disabled = gesperrt || !b.vorbereitung;
    oeffnenKnopf.disabled = b.beschaeftigt || laufend;
    name.eingabe.disabled = b.beschaeftigt || laufend; pfad.eingabe.disabled = b.beschaeftigt || laufend;
    abbrechen.hidden = !laufend;
    abbrechen.disabled = b.beschaeftigt || b.job?.phase === 'veröffentlichen';
    pruefen.hidden = !laufend || !b.fehler;
    pruefen.disabled = b.beschaeftigt;
    plan.textContent = b.vorbereitung
      ? b.vorbereitung.projekt + ' · ' + b.vorbereitung.medien.length + ' Medien · ' + paketBytes(b.vorbereitung.platzbedarfBytes) + ' benötigt. Freier Speicherplatz wird hier nicht gemessen.'
      : 'Zuerst den gesicherten Projektstand prüfen.';
    medien.hidden = !b.vorbereitung;
    if (vorherigerPlan !== b.vorbereitung) {
      vorherigerPlan = b.vorbereitung;
      medienListe.replaceChildren(...(b.vorbereitung?.medien || []).map(m => {
        const zeile = baue('li', null, String(m.relativePath || m.sourceId || 'Medium') + ' · ' + paketBytes(m.bytes));
        zeile.title = String(m.hashAlgorithm || '') + ': ' + String(m.hash || 'unbekannt'); return zeile;
      }));
    }
    fortschritt.hidden = !b.job;
    if (Number.isFinite(b.job?.gesamtBytes) && b.job.gesamtBytes > 0 && Number.isFinite(b.job?.bytes) && b.job.bytes >= 0) {
      fortschritt.max = b.job.gesamtBytes; fortschritt.value = Math.min(b.job.bytes, b.job.gesamtBytes);
    } else { fortschritt.removeAttribute('value'); }
    fortschrittText.textContent = b.job ? paketBytes(b.job.bytes) + ' von ' + paketBytes(b.job.gesamtBytes) + ' Medien' : '';
    ergebnis.label.hidden = !b.ergebnis;
    if (b.ergebnis) ergebnis.eingabe.value = b.ergebnis.pfad;
    meldung.textContent = b.meldung; meldung.dataset.fehler = String(b.fehler);
    kasten.dataset.phase = b.job?.phase || (b.vorbereitung ? 'bereit' : 'leer');
    kasten.dataset.abschluss = b.ergebnis ? 'bestaetigt' : 'offen';
  }
  vorbereiten.addEventListener('click', () => void steuerung.vorbereiten());
  kopieren.addEventListener('click', () => void steuerung.kopieren(paket.eingabe.value));
  abbrechen.addEventListener('click', () => void steuerung.abbrechen());
  pruefen.addEventListener('click', () => void steuerung.aktualisieren());
  oeffnenKnopf.addEventListener('click', () => void steuerung.paketOeffnen(pfad.eingabe.value, name.eingabe.value));
  kasten.addEventListener('toggle', () => {
    if (kasten.open && !paket.eingabe.value && stand().name) paket.eingabe.value = stand().name;
  });
  zeichne(steuerung.bild());
  return steuerung;
}
