import { EINSTELLUNGS_BEREICHE, EINSTELLUNGS_ZIELE, einstellungsTreffer } from './einstellungen-katalog.js';

export function ruesteEinstellungsSuche(wurzel, { zeigeOrt, zeigeSuche, schliesseSuche, vorOeffnen, andereSeite = () => false, heim = () => false }) {
  if (!wurzel) return null;
  const dokument = wurzel.ownerDocument;
  const feld = wurzel.querySelector('[data-einst-suche]');
  const liste = wurzel.querySelector('[data-einst-treffer]');
  const status = wurzel.querySelector('[data-einst-suchstand]');
  const filter = wurzel.querySelector('[data-einst-filter]');
  const fenster = dokument.defaultView;
  const seite = fenster.location.pathname.endsWith('/schnitt.html') ? 'schnitt' : 'pult';
  const parameter = new URLSearchParams(fenster.location.search);
  let fremderEinstieg = parameter.has('einstZiel');
  let bereich = '', markiert = null, rueckziel = null, geoeffnet = [], rueckOrt = null;
  const rueckweg = dokument.createElement('button');
  rueckweg.type = 'button';
  rueckweg.className = 'knopf knopf-still einst-suche-rueckweg';
  rueckweg.textContent = 'Zurück zur Einstellungssuche';
  rueckweg.hidden = true;
  dokument.body.append(rueckweg);

  function fokussiere(element) {
    element.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
    element.focus({ preventScroll: true });
  }
  /**
   * Der Rueckweg liegt unten im Bild, ueber die ganze Breite. Sitzt das Ziel selbst am Fensterboden (die Klappe der Piano-Roll ist
   * das letzte Ding der Schnittseite und so breit wie das Fenster), deckte er es zu: Dann schrumpft er und geht in die rechte Ecke -
   * Beschriftung und Mitte des Ziels bleiben frei.
   */
  function rueckwegAusweichen() {
    rueckweg.removeAttribute('data-rechts');
    if (rueckweg.hidden || !markiert?.isConnected) return;
    const z = markiert.getBoundingClientRect(), r = rueckweg.getBoundingClientRect();
    if (z.bottom > r.top && z.top < r.bottom && z.right > r.left && z.left < r.right) rueckweg.setAttribute('data-rechts', '');
  }
  function halteSuchzielImBild() {
    if (!markiert?.isConnected || dokument.activeElement !== markiert
      || !markiert.classList.contains('einst-suchziel') || rueckweg.hidden
      || markiert.getClientRects().length === 0) return;
    markiert.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
    rueckwegAusweichen();
  }
  function raeumeZiel() {
    fenster.removeEventListener('resize', halteSuchzielImBild);
    markiert?.classList.remove('einst-suchziel'); markiert = null;
    for (const details of geoeffnet) if (details.isConnected) details.open = false;
    geoeffnet = [];
    rueckOrt?.(); rueckOrt = null;
  }
  function zurueck() {
    raeumeZiel();
    if (fremderEinstieg && heim()) { fremderEinstieg = false; rueckweg.hidden = true; return; }
    if (fremderEinstieg && fenster.opener && !fenster.opener.closed) {
      fenster.opener.focus(); fenster.close(); return;
    }
    zeigeSuche();
    markiert?.classList.remove('einst-suchziel');
    markiert = null;
    rueckweg.hidden = true;
    fokussiere(rueckziel?.isConnected ? rueckziel : feld);
  }
  rueckweg.addEventListener('click', zurueck);
  rueckweg.addEventListener('keydown', ev => {
    if (ev.key === 'Escape') { ev.preventDefault(); ev.stopPropagation(); zurueck(); }
  });
  function zeigeZielfehler(ziel, knopf, meldung) {
    zeigeSuche(); status.textContent = ziel.titel + ': ' + meldung + '.';
    rueckweg.hidden = !fremderEinstieg;
    // showModal kann den Fokus auf den Schließenknopf setzen. Der nächste
    // Enter soll denselben Treffer erneut versuchen, nicht die Suche schließen.
    fokussiere(knopf?.isConnected && knopf.getClientRects().length ? knopf : feld);
  }
  function oeffne(ziel, knopf) {
    if (ziel.seite !== seite) {
      if (andereSeite({ ziel: ziel.id, suche: feld.value })) return;
      const adresse = new URL(ziel.seite === 'schnitt' ? '/schnitt.html' : '/', fenster.location.href);
      adresse.searchParams.set('einstZiel', ziel.id);
      adresse.searchParams.set('einstSuche', feld.value);
      adresse.searchParams.set('einstBereich', bereich);
      const neu = fenster.open(adresse.href, '_blank');
      if (!neu) status.textContent = 'Einstellungsfenster blockiert. Das Öffnen weiterer Fenster für diese Anwendung erlauben und erneut wählen.';
      return;
    }
    raeumeZiel();
    // Erst am tatsächlichen Ziel lesen, dann öffnen. Ein fehlendes Ziel verändert keine Ansicht.
    const element = dokument.querySelector(ziel.selektor);
    if (!element) {
      zeigeZielfehler(ziel, knopf, 'derzeit nicht verfügbar'); return;
    }
    geoeffnet = [];
    for (let p = element.parentElement; p; p = p.parentElement) {
      // Der Griff eines <details> (sein <summary>) ist selbst das Ziel und auch zugeklappt zu sehen: Er braucht es nicht offen.
      if (p.tagName === 'DETAILS' && !p.open && !(element.tagName === 'SUMMARY' && element.parentElement === p)) { geoeffnet.push(p); p.open = true; }
    }
    const ruecknahme = zeigeOrt(ziel);
    rueckOrt = typeof ruecknahme === 'function' ? ruecknahme : null;
    const fokus = element.disabled ? element.closest('label, .regler, .geraetewahl') ?? element.parentElement : element;
    if (!fokus || fokus.getClientRects().length === 0) {
      raeumeZiel(); zeigeZielfehler(ziel, knopf, 'derzeit nicht sichtbar'); return;
    }
    markiert?.classList.remove('einst-suchziel');
    markiert = fokus; markiert.classList.add('einst-suchziel');
    if (fokus.tabIndex < 0 && !fokus.hasAttribute('tabindex')) fokus.tabIndex = -1;
    rueckziel = knopf; rueckweg.hidden = false;
    fenster.addEventListener('resize', halteSuchzielImBild);
    fokussiere(fokus);
    rueckwegAusweichen();
  }
  function zeichne() {
    const treffer = einstellungsTreffer(feld.value, bereich);
    liste.replaceChildren();
    for (const z of treffer) {
      const li = dokument.createElement('li');
      const knopf = dokument.createElement('button');
      knopf.type = 'button';
      knopf.className = 'einst-suchtreffer';
      knopf.dataset.einstZiel = z.id;
      const titel = dokument.createElement('strong'); titel.textContent = z.titel;
      const ort = dokument.createElement('span'); ort.textContent = (z.seite === 'schnitt' ? 'Schnitt' : 'Pult') + ' · ' + EINSTELLUNGS_BEREICHE[z.bereich] + ' · ' + z.hinweis;
      knopf.append(titel, ort);
      if (z.meta?.standard) {
        const vorgabe = dokument.createElement('span'); vorgabe.textContent = 'Vorgabe: ' + z.meta.standard; knopf.append(vorgabe);
      }
      knopf.addEventListener('click', () => oeffne(z, knopf));
      li.append(knopf); liste.append(li);
    }
    status.textContent = treffer.length ? treffer.length + ' Ziele. Enter öffnet den ersten Treffer; Pfeiltasten wählen.' : 'Kein Treffer. Anderen Suchbegriff oder Bereich wählen.';
    for (const k of filter.querySelectorAll('button')) k.setAttribute('aria-pressed', String(k.dataset.bereich === bereich));
  }
  for (const [id, titel] of [['', 'Alle'], ...Object.entries(EINSTELLUNGS_BEREICHE)]) {
    const k = dokument.createElement('button');
    k.type = 'button'; k.className = 'knopf knopf-still knopf-schmal'; k.dataset.bereich = id; k.textContent = titel;
    k.addEventListener('click', () => { bereich = id; zeichne(); });
    filter.append(k);
  }
  feld.addEventListener('input', zeichne);
  wurzel.addEventListener('keydown', ev => {
    // Suchnavigation darf nicht den globalen Crossfader/Transport bedienen.
    if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End', 'Enter', ' ', 'Escape'].includes(ev.key)) ev.stopPropagation();
    if (ev.isComposing || ev.ctrlKey || ev.metaKey || ev.altKey) return;
    const knoepfe = [...liste.querySelectorAll('button')];
    const i = knoepfe.indexOf(dokument.activeElement);
    if (ev.key === 'Escape') {
      ev.preventDefault();
      if (typeof schliesseSuche === 'function') schliesseSuche();
      else feld.focus();
      return;
    }
    if (ev.target === feld && ev.key === 'Enter') { ev.preventDefault(); knoepfe[0]?.click(); return; }
    if (ev.target !== feld && i < 0) return;
    if (ev.key === 'ArrowDown' || ev.key === 'ArrowUp') {
      ev.preventDefault();
      const n = i < 0 ? (ev.key === 'ArrowDown' ? 0 : knoepfe.length - 1) : Math.max(0, Math.min(knoepfe.length - 1, i + (ev.key === 'ArrowDown' ? 1 : -1)));
      knoepfe[n]?.focus();
    } else if (i >= 0 && (ev.key === 'Home' || ev.key === 'End')) {
      ev.preventDefault(); knoepfe[ev.key === 'Home' ? 0 : knoepfe.length - 1]?.focus();
    }
  });
  if (parameter.has('einstSuche')) feld.value = parameter.get('einstSuche');
  let mitgebrachterBereich = parameter.get('einstBereich');
  if (mitgebrachterBereich === 'geraete' || mitgebrachterBereich === 'puffer')
    mitgebrachterBereich = einstellungsTreffer('', mitgebrachterBereich)[0]?.bereich;
  if (Object.hasOwn(EINSTELLUNGS_BEREICHE, mitgebrachterBereich)) bereich = mitgebrachterBereich;
  zeichne();
  if (fremderEinstieg) {
    const ziel = EINSTELLUNGS_ZIELE.find(z => z.id === parameter.get('einstZiel'));
    fenster.setTimeout(() => {
      if (ziel) oeffne(ziel, liste.querySelector('[data-einst-ziel="' + ziel.id + '"]'));
      else { zeigeSuche(); status.textContent = 'Dieses Einstellungsziel ist nicht verfügbar. Ein anderes Ziel suchen oder zurückkehren.'; rueckweg.hidden = false; }
    }, 0);
  }
  return {
    zurueck,
    istFremd: () => fremderEinstieg,
    /** Ein Ziel aus der Suche einer anderen Seite, während diese schon offen steht. */
    fremd({ ziel: id, suche = '' }) {
      fremderEinstieg = true; bereich = ''; feld.value = suche; zeichne();
      const ziel = EINSTELLUNGS_ZIELE.find(z => z.id === id);
      if (ziel) oeffne(ziel, liste.querySelector('[data-einst-ziel="' + id + '"]'));
      else { zeigeSuche(); status.textContent = 'Dieses Einstellungsziel ist nicht verfügbar. Ein anderes Ziel suchen oder zurückkehren.'; rueckweg.hidden = false; }
    },
    schliessen() { raeumeZiel(); rueckweg.hidden = true; },
    oeffnen() {
      const ursprung = dokument.activeElement;
      if (ursprung?.isConnected && ursprung !== dokument.body && ursprung !== markiert
        && ursprung !== rueckweg && !wurzel.contains(ursprung) && ursprung.getClientRects().length)
        vorOeffnen?.(ursprung);
      raeumeZiel(); rueckweg.hidden = true; zeigeSuche(); fokussiere(feld); feld.select();
    },
  };
}
