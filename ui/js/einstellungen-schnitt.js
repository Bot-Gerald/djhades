import { ruesteEinstellungsSuche } from './einstellungen-suche.js';
import { oeffneVorlaeufig } from './schnitt-inspektor.js';
import { bitteHauptfenster, ruesteSchnittOrt } from './schnitt-ort.js';
import { symbol } from './symbole.js';

const dokument = document;
const knopf = dokument.createElement('button');
knopf.type = 'button'; knopf.className = 'einst-knopf';
knopf.id = 'schnitt-einstellung-finden'; knopf.title = 'Einstellung finden (Strg + ,)';
knopf.setAttribute('aria-label', knopf.title); knopf.append(symbol('zahnrad', 16));
// Rechts außen in der Kopfleiste, vor dem Thema: derselbe Ort wie das Zahnrad im Pult.
dokument.getElementById('schnitt-thema-knopf')?.before(knopf);
const dialog = dokument.createElement('dialog');
dialog.className = 'karte'; dialog.id = 'schnitt-einstellungssuche';
dialog.setAttribute('aria-labelledby', 'schnitt-einst-titel');
const wurzel = dokument.createElement('div'); wurzel.className = 'einst-suchbereich';
const titel = dokument.createElement('h2'); titel.id = 'schnitt-einst-titel'; titel.textContent = 'Einstellung finden';
const zu = dokument.createElement('button'); zu.type = 'button'; zu.className = 'knopf knopf-still'; zu.textContent = 'Schließen';
// Kam das Ziel aus einer anderen Seite, führt dieser Knopf dorthin zurück.
const rueck = dokument.createElement('button'); rueck.type = 'button';
rueck.className = 'knopf knopf-still'; rueck.textContent = 'Zurück zur Einstellungssuche';
rueck.hidden = !new URLSearchParams(location.search).has('einstZiel');
rueck.addEventListener('click', () => suche.zurueck());
let rueckFokus = null;
function schliesseDialog() {
  suche.schliessen(); dialog.close();
  const vorher = rueckFokus?.isConnected && rueckFokus !== dokument.body && rueckFokus.getClientRects().length > 0 ? rueckFokus : null;
  (vorher ?? knopf).focus({ preventScroll: true });
}
zu.addEventListener('click', schliesseDialog);
dialog.addEventListener('cancel', ev => { ev.preventDefault(); schliesseDialog(); });
const label = dokument.createElement('label'); label.htmlFor = 'schnitt-einst-suche'; label.textContent = 'Suche · Strg + ,';
const feld = dokument.createElement('input'); feld.type = 'search'; feld.id = 'schnitt-einst-suche'; feld.dataset.einstSuche = '';
feld.autocomplete = 'off'; feld.spellcheck = false; feld.placeholder = 'z. B. Raster, Nahansicht, Kopfhörer …';
const filter = dokument.createElement('div'); filter.dataset.einstFilter = ''; filter.className = 'einst-suchfilter';
filter.setAttribute('role', 'group'); filter.setAttribute('aria-label', 'Einstellungsbereich');
const stand = dokument.createElement('p'); stand.dataset.einstSuchstand = ''; stand.id = 'schnitt-einst-suchstand';
stand.className = 'einst-fussnote'; stand.setAttribute('role', 'status'); feld.setAttribute('aria-describedby', stand.id);
const liste = dokument.createElement('ul'); liste.dataset.einstTreffer = ''; liste.id = 'schnitt-einst-treffer'; liste.className = 'einst-suchliste';
feld.setAttribute('aria-controls', liste.id); wurzel.append(titel, zu, rueck, label, feld, filter, stand, liste); dialog.append(wurzel); dokument.body.append(dialog);
const suche = ruesteEinstellungsSuche(wurzel, {
  zeigeSuche() { rueck.hidden = !suche?.istFremd(); if (!dialog.open) { rueckFokus = dokument.activeElement; dialog.showModal(); } },
  schliesseSuche: schliesseDialog,
  andereSeite(wahl) { if (!bitteHauptfenster({ einstellung: wahl })) return false; if (dialog.open) schliesseDialog(); return true; },
  heim: () => { if (dialog.open) dialog.close(); return bitteHauptfenster({ heim: true }); },
  zeigeOrt(ziel) {
    dialog.close();
    const element = dokument.querySelector(ziel.selektor);
    // Ein Ziel im Inspektor: Die fünf Klappen des Bandes stehen dort als Abschnitte, und die Suche läuft nicht über ihre
    // `<details>`-Vorfahren. Sie öffnet die Klappe im Band — den Zustand des Abschnitts — und klappt den Inspektor auf, wenn er zu ist.
    if (element?.closest('.schnitt-inspektor')) {
      const abschnitt = element.closest('.insp-abschnitt');
      const klappe = abschnitt ? dokument.getElementById(abschnitt.dataset.klappe) : null;
      const klappeWarOffen = klappe?.open === true;
      const inspektorZurueck = oeffneVorlaeufig();
      if (klappe && !klappeWarOffen) klappe.open = true;
      return () => {
        if (klappe?.isConnected && !klappeWarOffen) klappe.open = false;
        inspektorZurueck();
      };
    }
    if (element?.closest('.schnitt-bib')) {
      const seite = dokument.querySelector('.schnitt-seite');
      // Die Einstellungsansicht erhält nur Sichtplatz; sie speichert keine neue Säulenvorgabe.
      if (seite?.dataset.saeule === 'zu') {
        seite.dataset.saeule = 'auf';
        const griff = dokument.getElementById('schnitt-saeule-knopf');
        const vor = griff && { text: griff.textContent, expanded: griff.getAttribute('aria-expanded'), label: griff.getAttribute('aria-label') };
        let vomMenschenGeaendert = false;
        const menschlicheWahl = () => { vomMenschenGeaendert = true; };
        griff?.addEventListener('click', menschlicheWahl, true);
        if (griff) { griff.textContent = '‹'; griff.setAttribute('aria-expanded', 'true'); griff.setAttribute('aria-label', 'Bibliothekssäule einklappen'); }
        return () => {
          griff?.removeEventListener('click', menschlicheWahl, true);
          if (vomMenschenGeaendert) return;
          if (seite.isConnected && seite.dataset.saeule === 'auf') seite.dataset.saeule = 'zu';
          if (griff?.isConnected && vor) {
            griff.textContent = vor.text;
            for (const [attribut, wert] of [['aria-expanded', vor.expanded], ['aria-label', vor.label]]) {
              if (wert === null) griff.removeAttribute(attribut); else griff.setAttribute(attribut, wert);
            }
          }
        };
      }
    }
  },
});
ruesteSchnittOrt({ einstellung: (wahl) => suche.fremd(wahl) });
knopf.addEventListener('click', () => suche.oeffnen());
dokument.addEventListener('keydown', ev => {
  if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && !ev.shiftKey && ev.key === ',') {
    ev.preventDefault(); ev.stopPropagation(); suche.oeffnen();
  }
}, true);
