/**
 * „Speicherplatz“ in den Einstellungen: Was die App selbst abgelegt hat und kein Stück mehr braucht, wird gezählt und auf
 * Wunsch gelöscht.
 *
 * Was weg darf, entscheidet allein die Engine, beim Löschen noch einmal neu. Diese Datei macht aus ihrem Bericht je Art eine
 * Zeile, einen Satz und die Tasten, die gerade einen Sinn haben.
 */

/** Die fünf Arten der Engine unter den Namen, die man aus der App kennt. */
export const PLATZ_ARTEN = Object.freeze([
  { art: 'freeze', symbol: 'frost', name: 'Eingefrorene Spuren' },
  { art: 'uebergabe', symbol: 'decks', name: 'Beats für Decks' },
  { art: 'vorschau', symbol: 'vergleich', name: 'A/B-Hörproben' },
  { art: 'instrumente', symbol: 'stems', name: 'Getrennte Instrumente' },
  { art: 'umkehr', symbol: 'klinge', name: 'Abgeleitetes Material' },
]);

export const NICHT_DABEI = 'Eigene Ausgaben, Aufnahmen und Stücke sind nicht mitgezählt und bleiben.';

/** So lange nimmt „… endgültig löschen?“ kein Ja an (länger als ein Doppelklick), und so lange bleibt die Frage stehen. */
const RUHE_MS = 600;
const FRAGE_MS = 5000;

const zahl = (n) => n.toLocaleString('de-DE');

/** Größen wie im Explorer: 1 GB sind 1024 MB. */
export function groesse(bytes) {
  const mb = bytes / 1048576;
  if (bytes > 0 && mb < 1) return 'unter 1 MB';
  if (mb < 1000) return zahl(Math.round(mb)) + ' MB';
  return (mb / 1024).toLocaleString('de-DE', { minimumFractionDigits: 1, maximumFractionDigits: 1 }) + ' GB';
}

/** Je Art und zusammen: was weg kann und was bleibt. Gilt für beide Läufe; nach dem Löschen ist Gelöschtes schon abgezogen. */
export function platzBild(bericht) {
  const arten = PLATZ_ARTEN.map(({ art }) => {
    const a = bericht.arten[art];
    return {
      art,
      weg: a.nieUebernommen - a.geloescht,
      wegBytes: a.nieUebernommenBytes - a.geloeschtBytes,
      bleibt: a.eintraege - a.nieUebernommen,
      bleibtBytes: a.bytes - a.nieUebernommenBytes,
    };
  });
  const summe = (feld) => arten.reduce((s, a) => s + a[feld], 0);
  const verlaeufe = bericht.offeneVerlaeufe;
  return {
    arten,
    weg: summe('weg'), wegBytes: summe('wegBytes'), bleibt: summe('bleibt'), bleibtBytes: summe('bleibtBytes'),
    geloescht: bericht.ausfuehren ? bericht.geloescht : null, geloeschtBytes: bericht.geloeschtBytes,
    weitere: bericht.weitereKandidaten,
    geprueft: !bericht.abgebrochen && !bericht.referenzpruefung.unvollstaendig && Array.isArray(verlaeufe),
    rueckwege: Array.isArray(verlaeufe) && verlaeufe.length > 0,
  };
}

/** Der Satz zu einem Stand. */
export function platzSatz(b) {
  const saetze = [];
  if (b.geloescht) saetze.push(`${groesse(b.geloeschtBytes)} sind frei geworden.`);
  else if (b.geloescht === 0) saetze.push('Nichts gelöscht.');
  if (b.geloescht !== null && b.weg) saetze.push(`${zahl(b.weg)} ${b.weg === 1 ? 'ließ' : 'ließen'} sich gerade nicht löschen.`);
  if (!b.geloescht && !b.geprueft) saetze.push('Nicht alles ließ sich prüfen, darum bleibt alles liegen.');
  else if (!b.geloescht) {
    if (b.geloescht === null && b.weg) saetze.push(`${groesse(b.wegBytes)} können weg${b.bleibt ? `, ${groesse(b.bleibtBytes)} bleiben` : ''}.`);
    else if (!b.weg && !b.bleibt) saetze.push('Hier liegt nichts.');
    else if (!b.weg && !b.rueckwege) saetze.push('Alles wird noch gebraucht oder ist keine Stunde alt.');
    if (b.rueckwege && b.bleibt) {
      saetze.push(`Solange Strg+Z in einem Stück noch etwas zurückholt, bleibt ${b.weg ? 'der Rest' : 'alles'} liegen. Nach dem nächsten Start der App noch einmal nachsehen.`);
    }
  }
  if (b.weitere) saetze.push('Es liegt noch mehr da: danach noch einmal nachsehen.');
  return saetze.map((s) => s[0].toUpperCase() + s.slice(1)).join(' ');
}

/** Fragt die Engine; `loeschen` löscht wirklich. */
export async function platzBericht(token, loeschen, hole = fetch) {
  let antwort;
  let bericht = null;
  try {
    antwort = await hole('/abgeleitet-aufraeumen?token=' + encodeURIComponent(token) + (loeschen ? '&ausfuehren=true' : ''),
      { method: loeschen ? 'POST' : 'GET', cache: 'no-store' });
    if (antwort.ok) bericht = await antwort.json();
  } catch { throw new Error('Keine Antwort von der Engine. Noch einmal nachsehen.'); }
  if (antwort.status === 503) throw new Error('Die Engine hat gerade zu tun. Gleich noch einmal nachsehen.');
  if (!bericht) throw new Error(`Das ging nicht (${antwort.status}).`);
  return bericht;
}

/**
 * Baut die Zeile mit den Tasten und je Art eine darunter. Die Arten stehen erst da, wenn gezählt ist: Gezählt wird nur auf
 * Druck, denn die Engine liest dafür jedes Projekt.
 *
 * @param {{dokument: Document, z: object, bereich: string, rahmen: (z: object) => any, h: Function, sym: Function,
 *   hole: (loeschen: boolean) => Promise<object>, neuZeigen: () => void}} bau
 * @returns {object[]} Zeilen für die Einstellungsseite, die mit den Tasten zuerst
 */
export function bauePlatzZeilen({ dokument, z, bereich, rahmen, h, sym, hole, neuZeigen }) {
  let bild = null;
  let laeuft = false;
  let gefragtUm = null;
  let uhr = 0;

  const ziel = { ...z, bereich, suchBereich: z.bereich };
  const kopf = rahmen(ziel);
  const satz = h('p');
  satz.setAttribute('role', 'status');
  const nichtDabei = h('p');
  kopf.text.append(satz, nichtDabei);

  const taste = (symbol, wort, tu) => {
    const k = h('button', 'knopf knopf-still einst-aktion');
    k.type = 'button';
    const text = h('span', '', wort);
    k.append(sym(symbol, 14), text);
    k.addEventListener('click', tu);
    return { k, text };
  };
  const nachsehen = taste('suche', 'Nachsehen', () => lauf(false));
  const loeschen = taste('weg', '', (ev) => {
    if (laeuft) return;
    if (gefragtUm !== null && ev.timeStamp - gefragtUm >= RUHE_MS) { lauf(true); return; }
    // Jeder frühere Druck beginnt die Ruhe neu: Eine gehaltene Eingabetaste drückt immer weiter und ist kein Ja.
    clearTimeout(uhr);
    gefragtUm = ev.timeStamp;
    uhr = setTimeout(frageWeg, FRAGE_MS);
    zeige();
  });
  nachsehen.k.dataset.einstAktion = 'platz-nachsehen';
  loeschen.k.dataset.einstAktion = 'platz-loeschen';
  loeschen.k.addEventListener('blur', frageWeg);
  kopf.bedienung.append(nachsehen.k);

  const arten = PLATZ_ARTEN.map((a) => {
    const id = 'platz-' + a.art;
    const r = rahmen({ id, typ: 'anzeige', bereich, symbol: a.symbol, name: a.name });
    const bleibt = h('small', 'einst-untertitel');
    r.text.append(bleibt);
    const werte = h('div', 'einst-messer');
    const anzahl = h('span', 'einst-wert');
    const platz = h('span', 'einst-wert');
    werte.append(anzahl, platz);
    r.bedienung.append(werte);
    // Ohne `z`: Die Suche kennt nur die Zeile mit den Tasten, denn diese hier stehen nicht immer da.
    return { id, bereich, wurzel: r.wurzel, bedienung: r.bedienung, verborgen: () => !bild, bleibt, anzahl, platz };
  });

  function frageWeg() {
    clearTimeout(uhr);
    if (gefragtUm === null) return;
    gefragtUm = null;
    zeige();
  }

  function zeige() {
    const kannWeg = !laeuft && Boolean(bild?.weg);
    if (kannWeg) {
      loeschen.text.textContent = groesse(bild.wegBytes) + (gefragtUm === null ? ' löschen' : ' endgültig löschen?');
      if (!loeschen.k.parentNode) kopf.bedienung.prepend(loeschen.k);
    } else if (loeschen.k.parentNode) {
      const hatteFokus = dokument.activeElement === loeschen.k;
      loeschen.k.remove();
      if (hatteFokus) nachsehen.k.focus({ preventScroll: true });
    }
    nichtDabei.textContent = bild ? NICHT_DABEI : '';
    arten.forEach((zeile, i) => {
      const a = bild?.arten[i];
      if (!a) return;
      zeile.anzahl.textContent = zahl(a.weg);
      zeile.platz.textContent = groesse(a.wegBytes);
      zeile.bleibt.textContent = a.bleibt ? `${zahl(a.bleibt)} ${a.bleibt === 1 ? 'bleibt' : 'bleiben'} · ${groesse(a.bleibtBytes)}` : '';
    });
  }

  async function lauf(wirklich) {
    if (laeuft) return;
    clearTimeout(uhr);
    gefragtUm = null;
    laeuft = true;
    satz.textContent = wirklich ? 'Löscht …' : 'Zählt …';
    zeige();
    try {
      bild = platzBild(await hole(wirklich));
      satz.textContent = platzSatz(bild);
    } catch (fehler) {
      bild = null;
      satz.textContent = fehler.message;
    }
    laeuft = false;
    zeige();
    neuZeigen();
  }

  // Wer die Einstellungen neu öffnet, sieht keine Zahlen von vorhin.
  dokument.addEventListener('hades-einstellungen-oeffnen', () => {
    if (laeuft) return;
    bild = null;
    satz.textContent = '';
    zeige();
  });

  return [{ id: ziel.id, bereich, z: ziel, wurzel: kopf.wurzel, bedienung: kopf.bedienung }, ...arten];
}
