/**
 * Aufräumen in der Bibliothek: Was wegkäme, steht vor dem Klick da, und danach steht der Weg zurück da.
 *
 * Die Engine zählt (`libClean` mit `zaehlen`, Antwort `libAufraeumen`), diese Datei macht daraus einen Satz und die Tasten,
 * die gerade einen Sinn haben. Titel, deren Laufwerk oder Ordner fehlt, bleiben in jedem Fall.
 */

const zahl = (n) => n.toLocaleString('de-DE');

/** Der Satz und die Tasten zu einem Stand: `[Text, aktion]`, in dieser Reihenfolge. */
export function aufraeumFrage({ ohneAngaben = 0, mitAngaben = 0, fern = {}, zurueck = 0 }) {
  const weg = ohneAngaben + mitAngaben;
  const saetze = [];
  const tasten = [];
  if (weg === 0) saetze.push('Keine Datei fehlt');
  else if (mitAngaben === 0) saetze.push(`${zahl(weg)} Titel ohne Datei`);
  else saetze.push(`${zahl(weg)} Titel ohne Datei, ${ohneAngaben ? `${zahl(mitAngaben)} davon` : 'alle'} mit Hotcues, Sternen oder Listenplatz`);
  for (const [ort, n] of Object.entries(fern)) saetze.push(`${ort} fehlt gerade: ${zahl(n)} Titel bleiben`);
  if (ohneAngaben > 0) tasten.push([`${zahl(ohneAngaben)} ${mitAngaben ? 'ohne Eigenes ' : ''}entfernen`, 'ohneAngaben']);
  if (mitAngaben > 0) tasten.push([`Alle ${zahl(weg)} entfernen`, 'alle']);
  if (zurueck > 0) tasten.push([`${zahl(zurueck)} zurückholen`, 'zurueckholen']);
  return { satz: saetze.join(' · '), tasten };
}

/** Zeichnet die Frage in ihre Zeile. `tat(aktion)` führt aus; „Schließen“ räumt nur die Zeile weg. */
export function zeigeAufraeumFrage(zeile, stand, tat) {
  if (!zeile) return;
  const { satz, tasten } = aufraeumFrage(stand);
  const text = document.createElement('span');
  text.textContent = satz;
  zeile.replaceChildren(text, ...[...tasten, ['Schließen', null]].map(([wort, aktion]) => {
    const taste = document.createElement('button');
    taste.type = 'button';
    taste.className = 'knopf knopf-still knopf-schmal';
    taste.textContent = wort;
    taste.addEventListener('click', () => {
      if (aktion === null) { zeile.hidden = true; return; }
      for (const t of zeile.querySelectorAll('button')) t.disabled = true;
      tat(aktion);
    });
    return taste;
  }));
  zeile.hidden = false;
}
