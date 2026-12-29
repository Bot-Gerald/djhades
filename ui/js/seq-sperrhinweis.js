/**
 * Lokale Werkzeuggrenzen (Auswahl, Verlauf, Stimmenzahl): der Titel bleibt für die
 * sichtbare Zeile beim Zeigen strukturiert lesbar. Die fachliche Sperrbedingung
 * bleibt beim jeweiligen Werkzeug.
 */
export function seqSperrHinweis(knopf, text = '') {
  if ((knopf.dataset.seqSperrhinweis ?? '') === text) return;
  if (text) {
    knopf.dataset.seqSperrhinweis = text;
    knopf.setAttribute('title', text);
    knopf.setAttribute('aria-description', text);
  } else {
    delete knopf.dataset.seqSperrhinweis;
    knopf.removeAttribute('title');
    knopf.removeAttribute('aria-description');
  }
}
