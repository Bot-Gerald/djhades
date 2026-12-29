// Die Presetleiste eines Gerätefensters, symmetrisch um ihre Anzeige: `neu` setzt auf das gewählte Preset zurück (nur nach einer Änderung
// von Hand), ‹ › blättern, die Anzeige (Name und Punkt „von Hand geändert“) öffnet per Klick die Liste mit Suche und den Gruppen „Werk“
// und „Eigene“, `sichern` fragt den Namen im Feld der Leiste.
//
// Kein Dialog.
import { geraeteArt, sichtbarePresets, werkPreset } from './geraet-katalog.js';
import { symbol } from './symbole.js';

let zaehler = 0;

function knopf(klasse, beschriftung, { sym = null, titel = null } = {}) {
  const b = document.createElement('button');
  b.type = 'button';
  b.className = klasse;
  if (sym) {
    b.append(symbol(sym, 14));
    b.setAttribute('aria-label', beschriftung);
  } else {
    b.textContent = beschriftung;
  }
  if (titel) b.title = titel;
  return b;
}

/**
 * @param {HTMLElement} wurzel
 * @param {{ art: string, katalog: object, eigene?: () => Promise<{ name: string, geaendertAm?: string }[]>,
 *           aktiv?: { quelle: 'werk'|'eigen', kennung: string, geaendert?: boolean },
 *           beiWahl?: (p: { quelle: string, kennung: string }) => void,
 *           beiSichern?: (name: string, o: { ersetzen: boolean }) => Promise<{ ok: boolean, satz?: string }|void>,
 *           beiLoeschen?: (name: string) => Promise<void>|void, beiZurueck?: () => void }} optionen
 */
export function erstellePresetleiste(wurzel, {
  art, katalog, eigene = async () => [], aktiv = null,
  beiWahl = () => {}, beiSichern = async () => ({ ok: true }), beiLoeschen = async () => {}, beiZurueck = () => {},
}) {
  const ac = new AbortController();
  const s = { signal: ac.signal };
  const nr = ++zaehler;
  const artInfo = geraeteArt(katalog, art);
  const werk = () => sichtbarePresets(artInfo, stand?.quelle === 'werk' ? stand.kennung : null).map((p) => ({ quelle: 'werk', kennung: p.kennung, name: p.name }));
  /** Ein Werkspreset unter einer früheren Kennung gilt als das heutige: Die Anzeige nennt nie die alte. */
  const heute = (a) => {
    const w = a?.quelle === 'werk' ? werkPreset(artInfo, a.kennung) : null;
    return w ? { ...a, kennung: w.kennung } : a;
  };
  let eigeneListe = [];
  let stand = heute(aktiv);

  const leiste = document.createElement('div');
  leiste.className = 'presetleiste';
  leiste.dataset.presetLeiste = '';
  leiste.setAttribute('role', 'group');
  leiste.setAttribute('aria-label', 'Preset');

  // Symmetrisch um die Anzeige: [neu] [‹] [Anzeige] [›] [sichern], alle Randknöpfe 24 × 24 gleicher Art.
  const zurueckBlatt = knopf('preset-blatt', 'Voriges Preset', { sym: 'links', titel: 'Voriges Preset' });
  const vorBlatt = knopf('preset-blatt', 'Nächstes Preset', { sym: 'rechts', titel: 'Nächstes Preset' });
  const name = document.createElement('output');
  name.className = 'preset-name';
  name.setAttribute('aria-live', 'polite');
  const nameText = document.createElement('span');
  const punkt = document.createElement('span');
  punkt.className = 'preset-geaendert';
  punkt.setAttribute('aria-hidden', 'true');
  punkt.textContent = '•';
  name.append(nameText, punkt);
  // Die Anzeige ist der Listenknopf: Ein Klick auf den Namen öffnet die Liste (wie ein Display mit Wahlrad).
  const listeKnopf = document.createElement('button');
  listeKnopf.type = 'button';
  listeKnopf.className = 'preset-liste-knopf';
  listeKnopf.title = 'Presets: Liste öffnen';
  const ab = symbol('ab', 12);
  ab.classList.add('preset-ab');
  listeKnopf.append(name, ab);
  listeKnopf.setAttribute('aria-haspopup', 'dialog');
  listeKnopf.setAttribute('aria-expanded', 'false');
  const sichern = knopf('preset-sichern', 'Als eigenes Preset sichern', { sym: 'sichern', titel: 'Als eigenes Preset sichern' });
  const reset = knopf('preset-reset', 'Auf das gewählte Preset zurücksetzen', { sym: 'neu', titel: 'Auf das gewählte Preset zurücksetzen' });

  // Das Feld für den Namen und die Rückfrage stehen in der Leiste, versteckt bis gebraucht.
  const sichernZone = document.createElement('div');
  sichernZone.className = 'preset-sichern-zone';
  sichernZone.hidden = true;
  const feld = document.createElement('input');
  feld.type = 'text';
  feld.className = 'preset-feld';
  feld.maxLength = 40;
  feld.setAttribute('aria-label', 'Name des eigenen Presets');
  feld.placeholder = 'Name';
  const ok = knopf('preset-ok', 'Sichern');
  const abbrechen = knopf('preset-abbrechen', 'Abbrechen');
  const frage = document.createElement('span');
  frage.className = 'preset-frage';
  frage.setAttribute('role', 'status');
  sichernZone.append(ok, abbrechen, frage);

  const liste = document.createElement('div');
  liste.className = 'preset-liste';
  liste.id = `preset-liste-${nr}`;
  // Eine nicht modale Aufklappfläche aus Suche und Liste: als Ganzes ein Dialog, darin die Auswahlliste.
  liste.setAttribute('role', 'dialog');
  liste.setAttribute('aria-label', 'Presets');
  liste.hidden = true;
  listeKnopf.setAttribute('aria-controls', liste.id);
  const suche = document.createElement('input');
  suche.type = 'search';
  suche.className = 'preset-suche';
  suche.setAttribute('aria-label', 'Presets durchsuchen');
  suche.placeholder = 'Suchen';
  const eintraege = document.createElement('div');
  eintraege.className = 'preset-eintraege';
  eintraege.setAttribute('role', 'listbox');
  eintraege.setAttribute('aria-label', 'Presets');
  liste.append(eintraege);

  leiste.append(reset, zurueckBlatt, listeKnopf, vorBlatt, sichern, sichernZone, liste);
  wurzel.append(leiste);

  const alle = () => werk().concat(eigeneListe.map((e) => ({ quelle: 'eigen', kennung: e.name, name: e.name })));
  const istAktiv = (p) => stand && p.quelle === stand.quelle && p.kennung === stand.kennung;

  function zeigeStand() {
    const p = alle().find(istAktiv);
    const text = p ? p.name : stand ? stand.kennung : 'Von Hand';
    nameText.textContent = text;
    punkt.hidden = !stand?.geaendert;
    listeKnopf.setAttribute('aria-label', `Preset ${text}${stand?.geaendert ? ', von Hand geändert' : ''}: Liste öffnen`);
    // Zurücksetzen hat nur etwas zu tun, wenn von Hand geändert ist.
    reset.disabled = !stand?.geaendert;
    const n = alle().length;
    zurueckBlatt.disabled = n < 2;
    vorBlatt.disabled = n < 2;
  }

  async function eigeneLaden() {
    try {
      eigeneListe = (await eigene()) || [];
    } catch {
      eigeneListe = [];
    }
    zeigeStand();
  }

  function blaettern(richtung) {
    const l = alle();
    if (!l.length) return;
    const i = l.findIndex(istAktiv);
    const j = i < 0 ? (richtung > 0 ? 0 : l.length - 1) : (i + richtung + l.length) % l.length;
    waehle(l[j]);
  }

  function waehle(p) {
    stand = { quelle: p.quelle, kennung: p.kennung, geaendert: false };
    zeigeStand();
    beiWahl({ quelle: p.quelle, kennung: p.kennung });
  }

  // ── Liste ──────────────────────────────────────────────────────────────────────────────────────────
  function baueListe() {
    const filter = suche.value.trim().toLowerCase();
    eintraege.replaceChildren();
    const gruppen = [['Werk', werk()], ['Eigene', eigeneListe.map((e) => ({ quelle: 'eigen', kennung: e.name, name: e.name }))]];
    for (const [titel, ps] of gruppen) {
      const treffer = ps.filter((p) => !filter || (globalThis.hadesSprache?.suche(p.name) ?? p.name).toLowerCase().includes(filter));
      const gruppe = document.createElement('div');
      gruppe.className = 'preset-gruppe';
      gruppe.setAttribute('role', 'group');
      const kopf = document.createElement('div');
      kopf.className = 'preset-gruppenname';
      kopf.id = `preset-${nr}-${titel}`;
      kopf.textContent = titel;
      gruppe.setAttribute('aria-labelledby', kopf.id);
      gruppe.append(kopf);
      if (!treffer.length) {
        const leer = document.createElement('div');
        leer.className = 'preset-leer';
        leer.textContent = titel === 'Eigene' && !filter ? 'Noch keine eigenen Presets' : 'Kein Treffer';
        gruppe.append(leer);
      }
      for (const p of treffer) {
        const zeile = document.createElement('div');
        zeile.className = 'preset-eintrag';
        const wahl = document.createElement('button');
        wahl.type = 'button';
        wahl.className = 'preset-wahl';
        wahl.setAttribute('role', 'option');
        wahl.setAttribute('aria-selected', String(Boolean(istAktiv(p))));
        wahl.textContent = p.name;
        wahl.tabIndex = -1;
        wahl.addEventListener('click', () => { schliesseListe(true); waehle(p); });
        zeile.append(wahl);
        if (p.quelle === 'eigen') {
          const mehr = knopf('preset-mehr', `Mehr zu ${p.name}`, { sym: 'mehr' });
          mehr.tabIndex = -1;
          mehr.addEventListener('click', () => frageLoeschen(zeile, p));
          zeile.append(mehr);
        }
        gruppe.append(zeile);
      }
      eintraege.append(gruppe);
    }
  }

  function frageLoeschen(zeile, p) {
    const rueck = document.createElement('div');
    rueck.className = 'preset-rueckfrage';
    rueck.setAttribute('role', 'group');
    rueck.setAttribute('aria-label', `${p.name} löschen?`);
    const satz = document.createElement('span');
    satz.textContent = `„${p.name}“ löschen?`;
    const ja = knopf('preset-ja', 'Löschen');
    const nein = knopf('preset-nein', 'Behalten');
    rueck.append(satz, ja, nein);
    zeile.replaceChildren(rueck);
    nein.focus();
    nein.addEventListener('click', () => { baueListe(); listeKnopf.focus(); });
    ja.addEventListener('click', async () => {
      ja.disabled = true;
      await beiLoeschen(p.name);
      await eigeneLaden();
      baueListe();
      suche.focus();
    });
  }

  function oeffneListe() {
    if (!sichernZone.hidden) schliesseSichern(false);
    liste.prepend(suche);
    liste.hidden = false;
    suche.value = '';
    listeKnopf.setAttribute('aria-expanded', 'true');
    leiste.dataset.offen = 'liste';
    eigeneLaden().then(baueListe);
    baueListe();
    suche.focus({ preventScroll: true });
  }
  function schliesseListe(fokusZurueck) {
    if (liste.hidden) return;
    liste.hidden = true;
    suche.remove();
    listeKnopf.setAttribute('aria-expanded', 'false');
    delete leiste.dataset.offen;
    if (fokusZurueck) listeKnopf.focus({ preventScroll: true });
  }

  // ── Sichern ────────────────────────────────────────────────────────────────────────────────────────
  let ersetzenGefragt = null;
  function oeffneSichern() {
    schliesseListe(false);
    sichernZone.prepend(feld);
    sichernZone.hidden = false;
    leiste.dataset.offen = 'sichern';
    ersetzenGefragt = null;
    frage.textContent = '';
    ok.textContent = 'Sichern';
    feld.value = '';
    feld.removeAttribute('aria-invalid');
    eigeneLaden();
    feld.focus({ preventScroll: true });
  }
  function schliesseSichern(fokusZurueck) {
    if (sichernZone.hidden) return;
    sichernZone.hidden = true;
    feld.remove();
    delete leiste.dataset.offen;
    ersetzenGefragt = null;
    if (fokusZurueck) sichern.focus({ preventScroll: true });
  }
  async function bestaetigeSichern() {
    const n = feld.value.trim();
    if (!n) {
      feld.setAttribute('aria-invalid', 'true');
      frage.textContent = 'Einen Namen eingeben';
      return;
    }
    const vorhanden = eigeneListe.some((e) => e.name === n);
    if (vorhanden && ersetzenGefragt !== n) {
      ersetzenGefragt = n;
      // Der Fokus bleibt im Feld: Ein zweites Enter ersetzt, Weiterschreiben fragt neu.
      frage.textContent = `„${n}“ gibt es schon. Ersetzen?`;
      ok.textContent = 'Ersetzen';
      return;
    }
    ok.disabled = true;
    let antwort;
    try {
      antwort = await beiSichern(n, { ersetzen: vorhanden });
    } finally {
      ok.disabled = false;
    }
    if (antwort && antwort.ok === false) {
      frage.textContent = antwort.satz || 'Nicht gesichert';
      return;
    }
    stand = { quelle: 'eigen', kennung: n, geaendert: false };
    await eigeneLaden();
    schliesseSichern(true);
  }

  // ── Hörer ──────────────────────────────────────────────────────────────────────────────────────────
  zurueckBlatt.addEventListener('click', () => blaettern(-1), s);
  vorBlatt.addEventListener('click', () => blaettern(1), s);
  listeKnopf.addEventListener('click', () => (liste.hidden ? oeffneListe() : schliesseListe(true)), s);
  sichern.addEventListener('click', () => (sichernZone.hidden ? oeffneSichern() : schliesseSichern(true)), s);
  reset.addEventListener('click', () => {
    if (!stand) return;
    stand = { ...stand, geaendert: false };
    zeigeStand();
    beiZurueck();
  }, s);
  ok.addEventListener('click', bestaetigeSichern, s);
  abbrechen.addEventListener('click', () => schliesseSichern(true), s);
  feld.addEventListener('input', () => {
    feld.removeAttribute('aria-invalid');
    if (ersetzenGefragt !== null && feld.value.trim() !== ersetzenGefragt) {
      ersetzenGefragt = null;
      frage.textContent = '';
      ok.textContent = 'Sichern';
    }
  }, s);
  feld.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); bestaetigeSichern(); }
  }, s);
  suche.addEventListener('input', baueListe, s);
  suche.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      eintraege.querySelector('.preset-wahl')?.focus();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      eintraege.querySelector('.preset-wahl')?.click();
    }
  }, s);
  eintraege.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const wahlen = [...eintraege.querySelectorAll('.preset-wahl')];
    const i = wahlen.indexOf(document.activeElement);
    const j = i + (e.key === 'ArrowDown' ? 1 : -1);
    if (j < 0) suche.focus(); else wahlen[Math.min(wahlen.length - 1, j)]?.focus();
  }, s);
  // Escape: erst die offene Liste oder das Feld, und dann nicht weiter zum Fenster.
  leiste.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    if (!liste.hidden) { e.preventDefault(); e.stopPropagation(); schliesseListe(true); return; }
    if (!sichernZone.hidden) { e.preventDefault(); e.stopPropagation(); schliesseSichern(true); }
  }, s);
  // Ein Klick ausserhalb schließt die Liste (ohne den Fokus zu holen).
  document.addEventListener('pointerdown', (e) => {
    if (!liste.hidden && !leiste.contains(e.target)) schliesseListe(false);
  }, { signal: ac.signal, capture: true });

  zeigeStand();
  eigeneLaden();

  return {
    element: leiste,
    /** Setzt die Herkunft des Klangs (aus dem Projekt): Name und Punkt „von Hand geändert“. */
    setzeAktiv(neu) {
      stand = heute(neu);
      zeigeStand();
    },
    /** Ob ein Menü oder das Namensfeld offen ist (Escape-Stufe des Fensters). */
    menueOffen() {
      return !liste.hidden || !sichernZone.hidden;
    },
    zerstoere() {
      ac.abort();
      leiste.remove();
    },
  };
}
