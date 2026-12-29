/**
 * Das Menü der titelgebundenen Marke — dasselbe am Deck und im Schnitt.
 *
 * Die Marke gehört dem Titel (Bibliothek), nicht dem Deck und nicht der Schnittspur. Wer das Menü öffnet, sagt, wie
 * die Befehle den Titel adressieren (`tat`: am Deck `{ deck }`, im Schnitt `{ pfad }`), was die erste Zeile nennt
 * (wem die Marke gehört, wo sie noch erscheint) und was „Hierhin springen“ an diesem Ort heisst.
 */

/** Abstand in CSS-Pixeln, in dem ein Rechtsklick eine vorhandene Marke trifft. */
export const TITELMARKE_TREFFER_PX = 6;

const menue = {
  /** @type {HTMLElement|null} */ el: null,
  /** Wessen Rückweg gilt: Deck-Kennung oder Pfad. */ schluessel: null,
  /** @type {{schluessel: string, marke: {id:number, name:string, s:number}, tat: Function}|null} */ geloescht: null,
  /** @type {HTMLElement|null} */ fokusZurueck: null,
};

/** Die Marke, die eine Stelle `s` trifft — die nächste innerhalb der Toleranz, sonst `null`. */
export function titelmarkeBei(marken, s, toleranzS) {
  let nahe = null;
  for (const m of Array.isArray(marken) ? marken : []) {
    if (!Number.isFinite(m?.s)) continue;
    const abstand = Math.abs(m.s - s);
    if (abstand <= toleranzS && (!nahe || abstand < Math.abs(nahe.s - s))) nahe = m;
  }
  return nahe;
}

/** Ist das Menü gerade offen? (Für Proben und für Aufrufer, die eine eigene Taste nicht doppelt belegen wollen.) */
export function titelmarkenMenueOffen() {
  return Boolean(menue.el && !menue.el.hidden);
}

export function titelmarkenMenueSchliessen() {
  if (!menue.el || menue.el.hidden) return;
  menue.el.hidden = true;
  menue.el.replaceChildren();
  menue.schluessel = null;
  const zurueck = menue.fokusZurueck;
  menue.fokusZurueck = null;
  if (zurueck?.isConnected && document.activeElement !== zurueck) zurueck.focus({ preventScroll: true });
}

function element() {
  if (menue.el) return menue.el;
  const el = document.createElement('div');
  el.className = 'titelmarke-menue';
  el.setAttribute('role', 'dialog');
  el.setAttribute('aria-label', 'Titelmarke');
  el.hidden = true;
  el.addEventListener('keydown', (ev) => {
    // Das offene Menü behält seine Tasten: Die Fläche dahinter soll weder teilen noch die Auswahl leeren.
    ev.stopPropagation();
    if (ev.key === 'Escape') {
      ev.preventDefault();
      titelmarkenMenueSchliessen();
    }
  });
  el.addEventListener('contextmenu', (ev) => ev.preventDefault());
  // Ein Druck ausserhalb schliesst es — wie jedes Menü.
  document.addEventListener('pointerdown', (ev) => {
    if (!el.hidden && !el.contains(/** @type {Node} */ (ev.target))) titelmarkenMenueSchliessen();
  }, true);
  document.body.append(el);
  menue.el = el;
  return el;
}

function knopf(text, wirkung, rolle) {
  const k = document.createElement('button');
  k.type = 'button';
  k.textContent = text;
  if (rolle) k.dataset.rolle = rolle;
  k.addEventListener('click', wirkung);
  return k;
}

function kopfzeile(text) {
  const kopf = document.createElement('div');
  kopf.className = 'tm-kopf';
  kopf.textContent = text;
  return kopf;
}

/** So lange nach dem letzten Druck ist ein weiterer noch keine Antwort: ein Doppelklick, eine gehaltene Eingabetaste. */
const RUHE_MS = 600;

/**
 * Ein Knopf, der einmal nachfragt, bevor er etwas Belegtes ersetzt — dasselbe Muster wie `fragtEinmalNach` im Pult:
 * Der erste Druck sagt, was verloren geht, der zweite tut es; nach vier Sekunden oder beim Verlassen gilt wieder der Ruhetext.
 */
function knopfMitNachfrage(ruhe, frage, wirkung, rolle) {
  const k = knopf(ruhe, () => {}, rolle);
  let zeitgeber = 0, gefragtUm = 0;
  const zurueck = () => {
    clearTimeout(zeitgeber);
    k.textContent = ruhe;
    delete k.dataset.fragt;
  };
  k.addEventListener('click', (e) => {
    if (k.dataset.fragt === 'true') {
      if (e.timeStamp - gefragtUm < RUHE_MS) { gefragtUm = e.timeStamp; return; }
      zurueck();
      wirkung();
      return;
    }
    gefragtUm = e.timeStamp;
    k.dataset.fragt = 'true';
    k.textContent = frage();
    zeitgeber = setTimeout(zurueck, 4000);
  });
  k.addEventListener('blur', zurueck);
  return k;
}

function namensfeld(wert, platzhalter, label, enter) {
  const feld = document.createElement('input');
  feld.type = 'text';
  feld.maxLength = 48;
  if (wert) feld.value = wert;
  if (platzhalter) feld.placeholder = platzhalter;
  feld.setAttribute('aria-label', label);
  feld.addEventListener('keydown', (ev) => {
    if (ev.key === 'Enter') {
      ev.preventDefault();
      enter();
    }
  });
  return feld;
}

/**
 * Der Weg „Marke → Hotcue“. Ein freier Platz heisst beim Namen; sind alle acht belegt, wählt man einen und der
 * Knopf fragt einmal nach — ein belegter Hotcue wird nie still ersetzt.
 *
 * @param {HTMLElement} el
 * @param {{id:number, name:string, s:number}} marke
 * @param {{cues: Array<number|null>, setze: (index:number, s:number, text:string) => void}} hotcue
 * @param {(s:number) => string} zeit
 */
function hotcueEintraege(el, marke, hotcue, zeit) {
  const cues = Array.isArray(hotcue.cues) ? hotcue.cues : [];
  const frei = cues.findIndex((c) => c == null);
  if (frei >= 0) {
    el.append(knopf(`Als Hotcue ${frei + 1} setzen (frei)`, () => {
      hotcue.setze(frei, marke.s, `Hotcue ${frei + 1} an „${marke.name}“ (${zeit(marke.s)}) gesetzt`);
      titelmarkenMenueSchliessen();
    }, 'tm-hotcue'));
    return;
  }
  if (!cues.length) return;
  const wahl = document.createElement('select');
  wahl.setAttribute('aria-label', 'Welchen belegten Hotcue ersetzen');
  wahl.dataset.rolle = 'tm-hotcue-wahl';
  cues.forEach((c, i) => {
    const o = document.createElement('option');
    o.value = String(i);
    o.textContent = `Hotcue ${i + 1} (belegt bei ${zeit(Number(c))})`;
    wahl.append(o);
  });
  wahl.value = String(cues.length - 1);
  const ersetzen = knopfMitNachfrage(
    'Belegten Hotcue ersetzen …',
    () => `Wirklich Hotcue ${Number(wahl.value) + 1} ersetzen?`,
    () => {
      const i = Number(wahl.value);
      hotcue.setze(i, marke.s, `Hotcue ${i + 1} ersetzt: jetzt „${marke.name}“ (${zeit(marke.s)})`);
      titelmarkenMenueSchliessen();
    },
    'tm-hotcue-ersetzen',
  );
  el.append(kopfzeile('Alle acht Hotcues sind belegt'), wahl, ersetzen);
}

/**
 * Öffnet das Menü.
 *
 * @param {object} o
 * @param {string} o.schluessel Deck-Kennung oder Pfad — wem der Rückweg nach dem Löschen gehört.
 * @param {string} o.kopf Die erste Zeile: wem die Marke gehört und wo sie noch erscheint.
 * @param {Array<{id:number, name:string, s:number}>} o.marken Die Marken des Titels.
 * @param {{id:number, name:string, s:number}|null} o.marke Die getroffene Marke, oder `null`: dann „setzen bei s“.
 * @param {number} o.s Die Stelle in Sekunden der Quelle.
 * @param {number} o.x
 * @param {number} o.y
 * @param {(aktion:string, felder:object, text:string) => void} o.tat Schickt `titelMarke` mit der Adresse des Ortes.
 * @param {(s:number) => string} o.zeit
 * @param {{wort:string, tut:() => void}|null} [o.springen] Was „Hierhin springen“ hier heisst.
 * @param {{cues: Array<number|null>, setze: Function}|null} [o.hotcue] „Marke → Hotcue“ (nur am Deck).
 * @param {HTMLElement|null} [o.fokusZurueck] Wohin der Fokus beim Schliessen geht.
 */
export function titelmarkenMenueOeffnen(o) {
  const el = element();
  el.replaceChildren();
  menue.schluessel = o.schluessel;
  menue.fokusZurueck = o.fokusZurueck ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
  el.append(kopfzeile(o.kopf));

  if (o.marke) {
    const marke = o.marke;
    el.append(kopfzeile(`„${marke.name}“ bei ${o.zeit(marke.s)}`));
    if (o.springen) {
      el.append(knopf(o.springen.wort, () => {
        o.springen.tut();
        titelmarkenMenueSchliessen();
      }, 'tm-springen'));
    }
    const feld = namensfeld(marke.name, '', 'Neuer Name der Marke', () => benennen());
    const benennen = () => {
      const neu = feld.value.trim();
      if (!neu || neu === marke.name) return;
      o.tat('benennen', { marke: marke.id, name: neu }, `Titelmarke „${marke.name}“ heisst jetzt „${neu}“`);
      titelmarkenMenueSchliessen();
    };
    el.append(feld, knopf('Umbenennen', benennen, 'tm-umbenennen'));
    if (o.hotcue) hotcueEintraege(el, marke, o.hotcue, o.zeit);
    el.append(knopf('Löschen', () => {
      o.tat('loeschen', { marke: marke.id }, `Titelmarke „${marke.name}“ gelöscht`);
      menue.geloescht = { schluessel: o.schluessel, marke: { ...marke }, tat: o.tat };
      rueckwegZeigen(o.zeit);
    }, 'tm-loeschen'));
  } else {
    const feld = namensfeld('', 'Name (frei lassen: „Marke N“)', 'Name der neuen Marke', () => setzen());
    const setzen = () => {
      const name = feld.value.trim();
      o.tat('setzen', name ? { s: o.s, name } : { s: o.s }, `Titelmarke bei ${o.zeit(o.s)} gesetzt`);
      titelmarkenMenueSchliessen();
    };
    el.append(feld, knopf(`Marke bei ${o.zeit(o.s)} setzen`, setzen, 'tm-setzen'));
  }
  const letzte = menue.geloescht;
  if (letzte && letzte.schluessel === o.schluessel && !o.marken.some((m) => m.id === letzte.marke.id)) {
    el.append(knopf(`Zurück: „${letzte.marke.name}“ wieder setzen`, () => zurueckSetzen(), 'tm-zurueck'));
  }
  el.append(knopf('Schliessen', titelmarkenMenueSchliessen, 'tm-schliessen'));

  el.hidden = false;
  // Im Fenster halten: Das Menü öffnet an der Stelle, aber nie über die Kante (CSSOM, die CSP erlaubt es).
  const r = el.getBoundingClientRect();
  el.style.left = `${Math.max(4, Math.min(o.x, window.innerWidth - r.width - 4))}px`;
  el.style.top = `${Math.max(4, Math.min(o.y, window.innerHeight - r.height - 4))}px`;
  // Der Fokus steht im Namensfeld, der Name ist gewählt: Tippen ersetzt ihn, Enter setzt oder benennt.
  const feldImMenue = el.querySelector('input');
  if (feldImMenue) {
    feldImMenue.focus();
    feldImMenue.select();
  } else {
    el.querySelector('button')?.focus();
  }
}

/** Nach dem Löschen: Das Menü bleibt mit dem Rückweg offen. */
function rueckwegZeigen(zeit) {
  const el = element();
  const letzte = menue.geloescht;
  if (!letzte) return;
  el.replaceChildren(
    kopfzeile(`„${letzte.marke.name}“ bei ${zeit(letzte.marke.s)} gelöscht`),
    knopf('Zurück\u2060\u2060', () => zurueckSetzen(), 'tm-zurueck'),
    knopf('Schliessen', titelmarkenMenueSchliessen, 'tm-schliessen'),
  );
  el.querySelector('button')?.focus();
}

/** Der Rückweg: dieselbe Kennung, derselbe Name, dieselbe Stelle. */
function zurueckSetzen() {
  const letzte = menue.geloescht;
  if (!letzte) return;
  const { marke } = letzte;
  letzte.tat('setzen', { marke: marke.id, s: marke.s, name: marke.name }, `Titelmarke „${marke.name}“ wieder gesetzt`);
  menue.geloescht = null;
  titelmarkenMenueSchliessen();
}
