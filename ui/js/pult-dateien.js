import { pultListe, pultSichern, pultLaden, pultStartSetzen } from './protocol.js';

function wartesatz(art, name) {
  switch (art) {
    case 'liste': return 'Pulte werden gelesen …';
    case 'laden': return `Pult „${name}“ wird geladen …`;
    case 'start': return `„${name}“ wird als Startpult gemerkt …`;
    case 'startAus': return 'Startpult wird abgewählt …';
    default: return `Pult „${name}“ wird gesichert …`;
  }
}

/** Was nach dem `ok` der Engine in der Standzeile steht. */
function oksatz(art, name, startpultErsetzt) {
  switch (art) {
    case 'laden': return `Pult „${name}“ geladen.`;
    case 'start': return `Beim Start wird „${name}“ geladen.`;
    case 'startAus': return 'Beim Start wird kein Pult geladen.';
    // Wer das Startpult ersetzt, ändert, was der nächste Start lädt — gewollt, der Name ist die Wahl.
    default: return `Pult „${name}“ gesichert.` + (startpultErsetzt ? ' Der nächste Start lädt diesen Stand.' : '');
  }
}

/** Ein eigener Auftrag pro Karte, IDs kommen aus derselben Quelle wie alle anderen Befehle. */
export function pultDateiAuftraege({ neueId, sende, notiere = () => {}, beiStand = () => {}, warte = setTimeout, loescheTimer = clearTimeout, timeoutMs = 10000 }) {
  let offen = null;
  // Das Startpult: `startpult` ist die Wahl, wie die Engine sie in `pultListe` meldet. `startErgebnis` ist, was das
  // Startpult in diesem Lauf der Engine ergab (`pultStart`); es gehört zur Engine dieser Verbindung.
  const stand = { namen: [], wartet: false, meldung: '', fehler: false, gelesen: false, startpult: null,
    startpultUnbrauchbar: false, startErgebnis: null };
  const abbild = () => ({ ...stand, namen: [...stand.namen], startErgebnis: stand.startErgebnis && { ...stand.startErgebnis } });
  const melden = () => beiStand(abbild());
  function beenden() {
    if (offen) loescheTimer(offen.timer);
    offen = null;
    stand.wartet = false;
  }
  function fehler(satz) { beenden(); stand.meldung = satz; stand.fehler = true; melden(); }
  function starten(art, name = '', ersetzen = false, behalten = false) {
    if (offen) return false;
    const sauber = String(name).trim();
    if (art !== 'liste' && art !== 'startAus' && !sauber) { fehler('Ein Pult braucht einen Namen.'); return false; }
    if ((art === 'laden' || art === 'start' || ersetzen) && !stand.namen.includes(sauber)) {
      fehler('Ein vorhandenes Pult in der Liste auswählen.'); return false;
    }
    if (art === 'sichern' && !ersetzen && stand.namen.includes(sauber)) {
      fehler('Dieser Name ist schon belegt. Einen neuen Namen wählen oder das ausgewählte Pult ausdrücklich ersetzen.'); return false;
    }
    const id = neueId();
    if (!Number.isSafeInteger(id) || id < 1) { fehler('Der Auftrag konnte nicht angelegt werden.'); return false; }
    const befehl = art === 'liste' ? pultListe(id)
      : art === 'laden' ? pultLaden(id, sauber)
        : art === 'start' ? pultStartSetzen(id, sauber)
          : art === 'startAus' ? pultStartSetzen(id, null)
            : pultSichern(id, sauber, ersetzen);
    const auftrag = { id, art, name: sauber, ersetzen, timer: null };
    offen = auftrag;
    stand.wartet = true;
    stand.fehler = false;
    if (!behalten) stand.meldung = wartesatz(art, sauber);
    auftrag.timer = warte(() => {
      if (offen !== auftrag) return;
      fehler('Keine Bestätigung erhalten. Das Ergebnis ist noch unbekannt; die Liste erneut lesen.');
    }, timeoutMs);
    melden();
    try { if (!sende(befehl, null)) { fehler('Keine Verbindung zur Engine.'); return false; } }
    catch (e) { fehler('Auftrag konnte nicht gesendet werden: ' + e.message); return false; }
    return true;
  }
  // `pultStart` trägt nur einen Namen, ob es lud, und sonst einen ganzen Satz. Unlesbares wird angenommen (es gehört
  // niemandem sonst) und ändert nichts.
  function startErgebnis(e) {
    const gueltig = typeof e.name === 'string' && typeof e.geladen === 'boolean'
      && (e.geladen || (typeof e.meldung === 'string' && e.meldung.trim() !== ''));
    if (!gueltig) return true;
    stand.startErgebnis = e.geladen
      ? { name: e.name, geladen: true, meldung: '' }
      : { name: e.name, geladen: false, meldung: e.meldung };
    if (e.geladen) notiere(`Startpult „${e.name}“ geladen.`, 'gut');
    else notiere('Startpult nicht geladen: ' + e.meldung, 'schlecht');
    melden();
    return true;
  }
  return {
    liste: () => starten('liste'),
    sichern: (name) => starten('sichern', name),
    ersetzen: (name) => starten('sichern', name, true),
    laden: (name) => starten('laden', name),
    start: (name) => starten('start', name),
    startAus: () => starten('startAus'),
    stand: abbild,
    verbindungWeg() { if (offen) fehler('Verbindung unterbrochen. Das Ergebnis des Auftrags ist noch unbekannt.'); },
    // Das Ergebnis gehört zur Engine dieser Verbindung; dieselbe Engine schickt es nach `hello` sofort wieder.
    verbindungReset() { stand.startErgebnis = null; melden(); },
    empfange(e) {
      // Vor der Nummernprüfung: `pultStart` kommt ohne Nummer und gilt auch ohne offenen Auftrag.
      if (e?.type === 'pultStart') return startErgebnis(e);
      if (!offen || !Number.isSafeInteger(e?.id) || e.id !== offen.id) return false;
      if (e.type === 'error') { fehler(e.message || 'Die Engine hat den Auftrag abgelehnt.'); return true; }
      if (offen.art === 'liste') {
        if (e.type !== 'pultListe') return false;
        if (!Array.isArray(e.namen) || e.namen.some((n) => typeof n !== 'string' || !n.trim())) {
          fehler('Die Engine hat keine gültige Pultliste geliefert.'); return true;
        }
        // Fehlt das Feld oder ist es null, ist keins gewählt. Alles andere als ein nicht leerer Name ist ein Eintrag,
        // den niemand laden kann: Die Liste gilt trotzdem — Laden und Ersetzen hängen nicht am Startpult —, und die Wahl
        // steht als unbrauchbar da, damit „Beim Start nichts laden“ sie herausnehmen kann.
        const gemeldet = e.startpult;
        const keins = gemeldet === undefined || gemeldet === null;
        const brauchbar = keins || (typeof gemeldet === 'string' && gemeldet.trim() !== '');
        stand.namen = [...new Set(e.namen)].sort((a, b) => a.localeCompare(b, 'de'));
        stand.startpult = brauchbar && !keins ? gemeldet : null;
        stand.startpultUnbrauchbar = !brauchbar;
        stand.gelesen = true;
        beenden();
        if (stand.meldung === 'Pulte werden gelesen …') stand.meldung = stand.namen.length ? `${stand.namen.length} Pulte verfügbar` : 'Noch kein Pult gesichert.';
        melden();
        return true;
      }
      if (e.type !== 'ok') return false;
      const { art, name, ersetzen } = offen;
      beenden();
      stand.fehler = false;
      stand.meldung = oksatz(art, name, ersetzen && name === stand.startpult);
      melden();
      // Eine Zustandsmeldung der Mischung zählt nie als Speicherquittung. Nach dem Sichern und nach jeder Wahl des
      // Startpults kommt die Liste neu — mit der Wahl, wie die Engine sie hält.
      if (art === 'sichern' || art === 'start' || art === 'startAus') starten('liste', '', false, true);
      return true;
    },
  };
}

/**
 * Die zwei Zeilen zum Startpult, rein aus dem Stand: Vor der ersten Liste der Engine steht nichts da — auch nicht
 * „kein Pult“, das wäre geraten. Ein Startpult, das nicht in der Liste steht, ist eines, dessen Datei fehlt.
 */
export function startpultZeilen(s) {
  let wahl = '';
  let wahlFehler = false;
  if (s?.gelesen) {
    if (s.startpultUnbrauchbar) { wahl = 'Beim Start: ein Eintrag ohne gültigen Namen'; wahlFehler = true; }
    else if (s.startpult === null || s.startpult === undefined) wahl = 'Beim Start: kein Pult';
    else if (Array.isArray(s.namen) && s.namen.includes(s.startpult)) wahl = `Beim Start: „${s.startpult}“`;
    else { wahl = `Beim Start: „${s.startpult}“ — die Datei fehlt`; wahlFehler = true; }
  }
  const e = s?.startErgebnis;
  const ergebnis = !e ? ''
    : e.geladen ? `Beim Start der Engine geladen: „${e.name}“.`
      : 'Beim Start der Engine nicht geladen: ' + e.meldung;
  return { wahl, wahlFehler, ergebnis, ergebnisFehler: Boolean(e && !e.geladen) };
}

/** Ob „Beim Start nichts laden“ etwas zu tun hat: eine Wahl mit Namen oder ein unbrauchbarer Eintrag. */
export function abwahlMoeglich(s) {
  return Boolean(s?.startpult || s?.startpultUnbrauchbar);
}

/** Die Karte nutzt vorhandene Regler und die zentrale Verbindung; sie erzeugt keinen Poller. */
export function ruestePultDateien(wurzel, haken) {
  if (!wurzel) return { empfange: () => false, verbindungWeg() {}, verbindungReset() {} };
  const name = wurzel.querySelector('[data-pult-datei="name"]');
  const liste = wurzel.querySelector('[data-pult-datei="liste"]');
  const sichern = wurzel.querySelector('[data-pult-datei="sichern"]');
  const laden = wurzel.querySelector('[data-pult-datei="laden"]');
  const ersetzen = wurzel.querySelector('[data-pult-datei="ersetzen"]');
  const lesen = wurzel.querySelector('[data-pult-datei="lesen"]');
  const meldung = wurzel.querySelector('[data-pult-datei="stand"]');
  const startWahl = wurzel.querySelector('[data-pult-datei="start-wahl"]');
  const startErgebnis = wurzel.querySelector('[data-pult-datei="start-ergebnis"]');
  const startSetzen = wurzel.querySelector('[data-pult-datei="start-setzen"]');
  const startAus = wurzel.querySelector('[data-pult-datei="start-aus"]');
  let letzter = { namen: [], wartet: false, startpult: null, startpultUnbrauchbar: false };
  function knoepfe() {
    const gewaehlt = letzter.namen.includes(liste.value);
    sichern.disabled = letzter.wartet || !name.value.trim() || letzter.namen.includes(name.value.trim());
    laden.disabled = letzter.wartet || !gewaehlt;
    ersetzen.disabled = letzter.wartet || !gewaehlt;
    ersetzen.textContent = gewaehlt ? `„${liste.value}“ ersetzen` : 'Ausgewähltes Pult ersetzen';
    // Knöpfe statt einer Auswahl: Pfeiltasten auf einem fokussierten `<select>` lösen sofort `change` aus, und eine
    // dauerhafte Wahl darf nicht beim Durchblättern kippen.
    startSetzen.disabled = letzter.wartet || !gewaehlt || liste.value === letzter.startpult;
    startSetzen.textContent = gewaehlt ? `„${liste.value}“ beim Start laden` : 'Ausgewähltes beim Start laden';
    startAus.disabled = letzter.wartet || !abwahlMoeglich(letzter);
    lesen.disabled = letzter.wartet;
    liste.disabled = letzter.wartet || !letzter.namen.length;
  }
  function zeile(el, text, istFehler) {
    el.textContent = text;
    el.hidden = !text;
    el.dataset.fehler = String(istFehler);
  }
  const auftraege = pultDateiAuftraege({ ...haken, beiStand(s) {
    letzter = s;
    const vorher = liste.value;
    liste.replaceChildren();
    const leer = document.createElement('option');
    leer.value = ''; leer.textContent = 'Pult auswählen …'; liste.append(leer);
    for (const n of s.namen) {
      const o = document.createElement('option'); o.value = n; o.textContent = n; liste.append(o);
    }
    if (s.namen.includes(vorher)) liste.value = vorher;
    meldung.textContent = s.meldung;
    meldung.dataset.fehler = String(s.fehler);
    const z = startpultZeilen(s);
    zeile(startWahl, z.wahl, z.wahlFehler);
    zeile(startErgebnis, z.ergebnis, z.ergebnisFehler);
    wurzel.setAttribute('aria-busy', String(s.wartet));
    knoepfe();
  } });
  name.addEventListener('input', knoepfe);
  liste.addEventListener('change', knoepfe);
  lesen.addEventListener('click', () => auftraege.liste());
  sichern.addEventListener('click', () => auftraege.sichern(name.value));
  laden.addEventListener('click', () => auftraege.laden(liste.value));
  ersetzen.addEventListener('click', () => auftraege.ersetzen(liste.value));
  startSetzen.addEventListener('click', () => auftraege.start(liste.value));
  startAus.addEventListener('click', () => auftraege.startAus());
  wurzel.addEventListener('toggle', () => { if (wurzel.open) auftraege.liste(); });
  knoepfe();
  return auftraege;
}
