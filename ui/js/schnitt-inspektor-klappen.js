// Die Werkzeuge des Inspektors als eine Fläche. Clip und Spur stehen offen auf der Platte.
export function ruesteInspektorKlappen(dokument) {
  // Nur die langen Sätze zu Verfahren bleiben auf Abruf: Sie sind Text und kein Regler.
  for (const hilfe of dokument.querySelectorAll('.schnitt-spektrum-hilfe, .schnitt-stems-hilfe')) {
    if (hilfe.closest('.insp-detail')) continue;
    const details = dokument.createElement('details');
    details.className = 'insp-detail';
    const summary = dokument.createElement('summary');
    summary.textContent = 'Verfahren und Hinweise';
    hilfe.before(details);
    details.append(summary, hilfe);
  }
  ruesteWerkzeugzeile(dokument);
}

/**
 * Symbol, Kurzwort und Name je Werkzeugfeld — der Schlüssel ist `data-klappe` des Abschnitts (die Kennung der Klappe im Band).
 * „Abschnitt“ und nicht „Abschnitte“: Ein Viertel der 280 px breiten Spalte fasst in 11 px kein Wort aus zehn Buchstaben.
 */
export const WERKZEUGE = Object.freeze({
  'schnitt-abschnitte': Object.freeze(['abschnitt', 'Abschnitt', 'Abschnitte: gewählte Clips gruppieren, wiederholen, auflösen']),
  'schnitt-slices': Object.freeze(['slices', 'Slices', 'Slices: an den Einsätzen teilen, Muster für den Sequenzer']),
  'schnitt-pegel': Object.freeze(['fader', 'Pegel', 'Pegel messen: Lautheit und Spitze, Ziel setzen']),
  'schnitt-spektrum': Object.freeze(['spektrum', 'Spektrum', 'Spektrum: einen Bereich aus Zeit und Tonhöhe dämpfen']),
  'schnitt-umkehr': Object.freeze(['umkehren', 'Umkehren', 'Umkehren: den Clip rückwärts, mit Hall oder Echo als neuen Clip']),
  'schnitt-stems': Object.freeze(['stems', 'Stems', 'Stems: einen Clip in Anteile zerlegen']),
});

/**
 * Die Werkzeugfelder öffnen gleich breite Symbolknöpfe mit Kurzwort. Der Zustand bleibt `open` an der Klappe im Band: Ein
 * Knopf setzt oder nimmt es wie der Bandgriff (die Klappe wird beim Klick gesucht — die Pegelklappe entsteht erst später), und
 * der Beobachter am Band zeigt es als `aria-pressed`, gleich wer es gesetzt hat (Bandgriff, Suche, Skript). Öffnet ein Knopf ein
 * Feld, schliessen die anderen: Über die Zeile ist höchstens eines offen.
 */
function ruesteWerkzeugzeile(dokument) {
  const abschnitte = dokument.getElementById('insp-abschnitte');
  if (!abschnitte || abschnitte.dataset.werkzeugzeile === 'ja') return;
  abschnitte.dataset.werkzeugzeile = 'ja';
  const zeile = dokument.createElement('div');
  zeile.className = 'insp-werkzeugzeile';
  zeile.id = 'insp-werkzeugzeile';
  zeile.setAttribute('role', 'group');
  zeile.setAttribute('aria-label', 'Werkzeuge');
  const knoepfe = [];
  const klappeVon = (knopf) => dokument.getElementById(knopf.dataset.klappe);
  const zeige = () => {
    for (const knopf of knoepfe) {
      const an = String(klappeVon(knopf)?.open === true);
      if (knopf.getAttribute('aria-pressed') !== an) knopf.setAttribute('aria-pressed', an);
    }
  };
  for (const abschnitt of abschnitte.querySelectorAll('[data-klappe]')) {
    const id = abschnitt.dataset.klappe;
    const [sym, wort, name] = WERKZEUGE[id] ?? [null, id, id];
    const knopf = dokument.createElement('button');
    knopf.type = 'button';
    knopf.className = 'insp-werkzeug';
    knopf.dataset.klappe = id;
    knopf.setAttribute('aria-pressed', 'false');
    knopf.setAttribute('aria-label', name);
    knopf.title = name;
    if (sym) {
      const bild = dokument.createElement('span');
      bild.dataset.sym = sym;
      bild.setAttribute('aria-hidden', 'true');
      knopf.append(bild);
    }
    const kurz = dokument.createElement('span');
    kurz.className = 'insp-werkzeug-wort';
    kurz.textContent = wort;
    knopf.append(kurz);
    knopf.addEventListener('click', () => {
      const klappe = klappeVon(knopf);
      if (!klappe) return;
      const auf = !klappe.open;
      if (auf) {
        for (const anderer of knoepfe) {
          const fremd = anderer === knopf ? null : klappeVon(anderer);
          if (fremd?.open) fremd.open = false;
        }
      }
      klappe.open = auf;
      zeige();
    });
    knoepfe.push(knopf);
    zeile.append(knopf);
  }
  // Aglaope ist ein Fenster und keine Klappe; ihr Knopf steht als letztes Werkzeug in derselben Fläche.
  const stimme = dokument.createElement('button');
  stimme.type = 'button';
  stimme.className = 'insp-werkzeug insp-stimme';
  stimme.dataset.stimmeOeffnen = '';
  stimme.setAttribute('aria-pressed', 'false');
  stimme.setAttribute('aria-label', 'Aglaope: die Stimme im gewählten Clip formen');
  stimme.title = 'Aglaope: Tonfang, Kehle, Harmonien, Flüstern, Schnipsel für den gewählten Clip';
  const stimmbild = dokument.createElement('span');
  stimmbild.dataset.sym = 'stimme';
  stimmbild.setAttribute('aria-hidden', 'true');
  const stimmwort = dokument.createElement('span');
  stimmwort.className = 'insp-werkzeug-wort';
  stimmwort.textContent = 'Stimme formen';
  stimme.append(stimmbild, stimmwort);
  zeile.append(stimme);
  abschnitte.before(zeile);
  const band = dokument.getElementById('schnitt-band');
  // Die Pegelklappe wird erst später gebaut: `childList` sieht sie kommen, und ihr erster Öffner im Band zeigt sich hier.
  if (band) new MutationObserver(zeige).observe(band, {
    subtree: true, childList: true, attributes: true, attributeFilter: ['open'],
  });
  zeige();
}
