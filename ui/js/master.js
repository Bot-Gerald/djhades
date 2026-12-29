// Die Master-Kette in der Mixer-Karte: Isolator, Filter und Limiter.

import {
  EqBand,
  Filtertyp,
  Grenzen,
  neueId,
  setLimiter,
  setMasterAusgang,
  setMasterEq,
  setMasterFilter,
} from './protocol.js';
import { ruesteDrehregler, ruesteRad, zeichneDrehregler } from './drehregler.js';
import { hzText } from './frequenz.js';
import { linearZuDb } from './pegel.js';
import { stelleWahl } from './leichte-anzeige.js';
import { FILTER_BILDER, bebildere } from './auswahl-bild.js';
import {
  MESS_DB_MIN,
  haltePegel,
  headroomBild,
  leererHalter,
  messAnteil,
  reduktionAnteil,
} from './pult-bild.js';

/** Der obere Anschlag der Master-Bänder. Muss zu `MASTER_BOOST_DB` passen. */
const BOOST_DB = 9;

/**
 * Die Beschriftung der Limiter-Stufen. Index 0 ist aus.
 *
 * Dieselbe Reihenfolge wie `LIMITER_STUFEN_DB` in `audio/master.rs`; die
 * Zahl ist Dezibel unter der Decke von −1,0 dBFS.
 */
const LIMITER_STUFEN = ['aus', '0 dB', '3 dB', '6 dB', '9 dB', '12 dB', '15 dB'];

/** Alles, was dieses Modul im DOM hält. */
const el = {};

/** Die Engine bestätigt es über die Mischung. */
const stand = {
  /** Knopfstellung je Band, 0…1. */
  eq: { [EqBand.LOW]: 0.5, [EqBand.MID]: 0.5, [EqBand.HIGH]: 0.5 },
  /** Der gemerkte Rückweg der Kill-Taste je Band, oder `null`. */
  killMerk: { [EqBand.LOW]: null, [EqBand.MID]: null, [EqBand.HIGH]: null },
  isolator: true,
  filter: 0,
  /** Die Güte. Ein eigener Regler fehlt am Master mit Absicht: Wer sie
   *  einstellen will, tut das im Kanalzug. Der Wert kommt aus der Mischung. */
  guete: 0.7071,
  filterTyp: Filtertyp.SWEEP,
  limiter: 0,
  modus: 'transparent',
  driveDb: 0,
  qualitaet: 'standard',
};

/** @type {(nachricht: object, satz: string|null) => void} */
let sende = () => {};
/** @type {(satz: string) => void} */
let notiere = () => {};
/** @type {() => void} */
let schmutzig = () => {};
/** Ein Zug an einem stetigen Regler markiert nur die Bedienung, kein Vollbild je Schritt. */
let bedient = () => {};

/**
 * Ein Zahlformat je Stellenzahl, einmal gebaut. Die Ausgabe ist dieselbe:
 * `toLocaleString` ist genau dieses Format.
 * @type {Map<number, Intl.NumberFormat>}
 */
const zahlFormate = new Map();

/** @param {number} wert
   @param {number} stellen */
function zahl(wert, stellen) {
  let format = zahlFormate.get(stellen);
  if (!format) {
    format = new Intl.NumberFormat('de-DE', {
      minimumFractionDigits: stellen,
      maximumFractionDigits: stellen,
    });
    zahlFormate.set(stellen, format);
  }
  return format.format(wert);
}

// ── Das Messfeld
//
// Gerechnet wird in `pult-bild.js`; hier wird nur geschrieben, und nur dort, wo sich ein Wert
// geändert hat: Die Schleife ruft `zeichne` bis zu sechzigmal je Sekunde.

/** Die Teile des Messfeldes, in `starte` gefunden. */
const mess = { feld: null, vor: null, nach: null, spiel: null, schutz: null };

/** Die gehaltenen Spitzen von `vor` und `nach`. */
const halter = { vor: leererHalter(), nach: leererHalter() };

const geschrieben = new Map();

/** Setzt eine Eigenschaft oder ein Attribut nur, wenn sie sich ändert. */
function setzeProp(knoten, name, wert) {
  if (!knoten) return;
  const schluessel = `${name}`;
  const stand = geschrieben.get(knoten) ?? {};
  if (stand[schluessel] === wert) return;
  stand[schluessel] = wert;
  geschrieben.set(knoten, stand);
  if (name.startsWith('--')) knoten.style.setProperty(name, wert);
  else knoten.setAttribute(name, wert);
}

function setzeText(knoten, text) {
  if (knoten && knoten.textContent !== text) knoten.textContent = text;
}

/** Ein Dezibelwert für die Zahl neben dem Balken: ohne Einheit (die kommt aus dem CSS), mit typografischem Minus. */
function messZahl(db) {
  if (!Number.isFinite(db) || db <= MESS_DB_MIN) return '−∞';
  const t = zahl(db, 1);
  return db > 0 ? `+${t}` : t.replace('-', '−');
}

/**
 * Baut Skala und Gitter des Messfeldes aus derselben Rechnung wie die Füllung. Beschriftet werden
 * vier Marken; −6 bekommt eine Linie und kein Wort, weil es neben −12 und der Null keinen Platz
 * hat.
 */
function baueMessSkala() {
  const skala = mess.feld.querySelector('.mm-skala');
  const gitter = document.createElement('span');
  gitter.className = 'mm-gitter';
  gitter.setAttribute('aria-hidden', 'true');
  for (const db of [-48, -24, -12, -6, 0]) {
    const stelle = `${messAnteil(db) * 100}%`;
    const linie = document.createElement('span');
    linie.className = 'mm-linie';
    linie.dataset.null = String(db === 0);
    linie.style.left = stelle;
    gitter.append(linie);
    if (db === -6) continue;
    const marke = document.createElement('span');
    marke.className = 'mm-marke';
    marke.dataset.null = String(db === 0);
    marke.style.left = stelle;
    marke.textContent = db === 0 ? '0' : String(db).replace('-', '−');
    skala?.append(marke);
  }
  mess.feld.append(gitter);
}

/**
 * Schreibt das Messfeld. `audio` ist der gemeldete Status; ohne ihn (keine Leitung) steht alles auf
 * Stille — dieselbe Regel wie bei jedem Pegel der Oberfläche.
 */
function zeichneMessfeld(audio) {
  if (!mess.feld) return;
  const jetzt = performance.now();
  for (const art of ['vor', 'nach']) {
    const db = linearZuDb(art === 'vor' ? audio?.masterVorPeak : audio?.masterNachPeak);
    halter[art] = haltePegel(halter[art], db, jetzt);
    const teile = mess[art];
    setzeProp(teile.fuell, '--fuellung', `${(messAnteil(db) * 100).toFixed(2)}%`);
    setzeProp(teile.halt, '--halt', `${(messAnteil(halter[art].db) * 100).toFixed(2)}%`);
    setzeProp(teile.halt, 'data-an', String(halter[art].db > MESS_DB_MIN));
    setzeText(teile.zahl, messZahl(db));
  }
  const r = audio?.limiterReduktionDb;
  setzeProp(mess.schutz.fuell, '--fuellung', `${(reduktionAnteil(r) * 100).toFixed(2)}%`);
  setzeText(mess.schutz.zahl, Number.isFinite(r) && r > 0.05 ? zahl(r, 1) : '0,0');
}

/** Die Namen der Ausgangsklänge, wie sie am Griff „Ausgang“ stehen. */
const KLANG_NAMEN = { transparent: 'Transparent', saturator: 'Saturator', clipper: 'Clipper', legacy: 'Legacy' };

/**
 * Der Zustand am Griff „Ausgang“: Was hinter der Klappe eingestellt ist und ob der Schutz gerade
 * arbeitet, steht am Knopf selbst — nicht erst in der offenen Tafel. `data-schutz="an"`, solange der
 * Limiter mindestens 0,1 dB absenkt (das Stylesheet zeichnet daraus das Licht), und der Ausgangsklang
 * als Wort in `output.mg-zustand`; gedämpft auf der Vorgabe Transparent, farbig, wenn ein Klang
 * bewusst formt. `setzeProp` und `setzeText` schreiben nur bei Änderung.
 */
function zeichneAusgangsGriff(audio) {
  const griff = el['ausgang-griff'];
  if (!griff) return;
  const r = audio?.limiterReduktionDb;
  setzeProp(griff, 'data-schutz', Number.isFinite(r) && r >= 0.1 ? 'an' : 'aus');
  const zustand = el['ausgang-zustand'];
  if (zustand) {
    setzeText(zustand, '');
    setzeProp(zustand, 'data-aus', String(stand.modus === 'transparent'));
  }
  const titel = `Ausgang: Ausgangsklang ${KLANG_NAMEN[stand.modus] ?? stand.modus} · Limiter, Drive, Qualität, Booth`;
  if (griff.title !== titel) griff.title = titel;
}

/** Der Headroom ist Teil des Messfeldes, wird aber an seiner Rechnung unten geschrieben. */
function zeichneHeadroom(spitzeDb, zielDb, hatDecke) {
  if (!mess.feld) return;
  const bild = headroomBild(spitzeDb, zielDb);
  const teile = mess.spiel;
  // Kein „−0,0“: Ein Abstand unter einem Zehntel Dezibel ist null.
  setzeText(teile.zahl, !bild.da ? '—' : Math.abs(bild.db) < 0.05 ? '0,0' : zahl(bild.db, 1).replace('-', '−'));
  setzeProp(teile.spanne, 'data-zustand', bild.da ? bild.zustand : 'aus');
  if (bild.da) {
    setzeProp(teile.spanne, '--von', `${(bild.von * 100).toFixed(2)}%`);
    setzeProp(teile.spanne, '--bis', `${(bild.bis * 100).toFixed(2)}%`);
  }
  setzeProp(teile.decke, 'data-an', String(hatDecke));
  if (hatDecke) setzeProp(teile.decke, '--decke', `${(messAnteil(zielDb) * 100).toFixed(2)}%`);
}

/**
 * Die Ablesung eines Bandes in Dezibel.
 *
 * Dieselbe Kurve wie in `dsp/eq.rs`, nur zum Anzeigen: oben linear in
 * Dezibel bis `BOOST_DB`, unten im Isolator-Modus quadratisch bis zur
 * exakten Null. Die Engine rechnet sie selbst noch einmal — hier steht sie,
 * damit am Knopf eine Zahl steht und nicht eine Reglerstellung.
 *
 * @param {number} u 0…1
 */
function bandText(u) {
  if (u >= 0.5) return `${zahl((BOOST_DB * (u - 0.5)) / 0.5, 1)} dB`;
  if (stand.isolator) {
    const t = 2 * u;
    if (t <= 0) return '−∞ dB';
    return `${zahl(20 * Math.log10(t * t), 1)} dB`;
  }
  return `${zahl((Grenzen.CUT_DB_VORGABE * (0.5 - u)) / 0.5, 1)} dB`;
}

/**
 * Die Ablesung des Filters.
 *
 * Dieselbe Kennlinie wie `abbildung_fuer` in `dsp/sweep.rs`: Beim Sweep
 * liegt um die Mitte eine Totzone, die festen Arten legen den ganzen Weg
 * auf 20 Hz…20 kHz.
 *
 * @param {number} u −1…+1
 * @param {string} typ
 */
function filterText(u, typ) {
  const hz = hzText;
  if (typ === Filtertyp.SWEEP) {
    if (Math.abs(u) < 0.02) return 'aus';
    const t = (Math.abs(u) - 0.02) / 0.98;
    return u < 0
      ? `LP ${hz(20000 * (20 / 20000) ** t)}`
      : `HP ${hz(20 * (20000 / 20) ** t)}`;
  }
  const marke = typ === Filtertyp.LP ? 'LP' : typ === Filtertyp.HP ? 'HP' : 'BP';
  return `${marke} ${hz(20 * (20000 / 20) ** ((u + 1) * 0.5))}`;
}

/** Schickt ein Band, so wie der Knopf gerade steht. */
function sendeBand(band) {
  sende(setMasterEq(neueId(), band, stand.eq[band], stand.isolator), null);
}

/** Setzt ein Band auf einen Wert und schickt ihn. */
function setzeBand(band, u) {
  stand.eq[band] = u;
  stand.killMerk[band] = null;
  if (el[band]) el[band].value = String(Math.round(u * 1000));
  schmutzig();
  sendeBand(band);
}

function sendeFilter() {
  sende(
    setMasterFilter(neueId(), stand.filter, stand.guete, stand.filterTyp),
    null,
  );
}

/** Die Paare aus Griff und Tafel — für „immer nur eine offen". */
const klappen = [];

/**
 * Schaltet eine Klappe des Kompaktprofils.
 *
 * Immer nur eine offen. Beide Tafeln liegen an derselben Stelle unter der
 * Master-Kette; zwei offene lägen übereinander und die untere wäre unerreichbar.
 *
 * @param {HTMLElement|null} griff
 * @param {HTMLElement|null} tafel
 */
let klappenWahlGeneration = 0;
function setzeKlappe(klappe, offen) {
  if (offen) for (const andere of klappen) {
    if (andere === klappe) continue;
    andere.tafel.dataset.offen = 'false';
    andere.griff.setAttribute('aria-expanded', 'false');
  }
  // Die Griffzeile: „Ausgang“ teilt sich seinen Platz mit den vier `<details>`
  // daneben — geht er auf, gehen sie zu.
  if (offen && klappe.griff.closest('.master-griffzeile')) schliesseGriffTafeln();
  klappe.tafel.dataset.offen = String(offen);
  klappe.griff.setAttribute('aria-expanded', String(offen));
}

/** Schliesst die `<details>` der Griffzeile (Prüfen, Signalweg, Pult, Tempo). */
function schliesseGriffTafeln(ausser = null) {
  for (const d of document.querySelectorAll('.master-griffzeile > details[open]')) {
    if (d !== ausser) d.open = false;
  }
}

/**
 * Die Griffzeile am Fuss der Master-Karte.
 *
 * Fünf Griffe, eine Stelle für ihre Tafel — also ist immer höchstens eine offen. Die
 * vier `<details>` halten das untereinander selbst (gemeinsames `name`,
 * HTML-Standard); hier kommt nur dazu, was der Standard nicht kennt: der Knopf
 * „Ausgang“ im Wechsel mit ihnen, und Escape.
 *
 * @param {HTMLElement|null} zeile
 */
function ruesteGriffzeile(zeile) {
  if (!zeile) return;
  for (const d of zeile.querySelectorAll(':scope > details')) {
    d.addEventListener('toggle', () => {
      if (!d.open) return;
      // Auch ohne `name`-Unterstützung des Browsers bleibt es bei einer Tafel.
      schliesseGriffTafeln(d);
      for (const k of klappen) {
        if (k.griff.closest('.master-griffzeile') && k.tafel.dataset.offen === 'true') setzeKlappe(k, false);
      }
    });
    // Escape schliesst die Tafel und gibt den Fokus an ihren Griff zurück —
    // dieselbe Schliesswahl wie bei „Ausgang“ (`ruesteKlappe`).
    d.addEventListener('keydown', (ereignis) => {
      if (ereignis.key !== 'Escape' || !d.open) return;
      d.open = false;
      d.querySelector(':scope > summary')?.focus();
    });
  }
}

/** Vorübergehende Suche; die eigene Rücknahme erhält jede spätere Klappenwahl. */
export function zeigeKlappeVoruebergehend(griffId) {
  const ziel = klappen.find(k => k.griff.id === griffId);
  if (!ziel || ziel.tafel.dataset.offen === 'true') return () => {};
  const vorher = klappen.map(k => ({klappe:k, offen:k.tafel.dataset.offen === 'true'}));
  const generation = klappenWahlGeneration;
  setzeKlappe(ziel, true);
  return () => {
    if (generation !== klappenWahlGeneration || !klappen.every(k => (k.tafel.dataset.offen === 'true') === (k === ziel))) return;
    for (const {klappe} of vorher) setzeKlappe(klappe, false);
    for (const {klappe, offen} of vorher) if (offen) setzeKlappe(klappe, true);
  };
}

function ruesteKlappe(griff, tafel) {
  if (!griff || !tafel) return;
  const klappe = {griff, tafel};
  klappen.push(klappe);
  griff.addEventListener('click', () => {
    klappenWahlGeneration += 1;
    setzeKlappe(klappe, tafel.dataset.offen !== 'true');
  });
  tafel.addEventListener('keydown', (ereignis) => {
    if (ereignis.key !== 'Escape') return;
    klappenWahlGeneration += 1;
    setzeKlappe(klappe, false);
    griff.focus();
  });
}
/**
 * Hängt den Block ein. Wird von `index.js` genau einmal gerufen.
 *
 * @param {{
 *   sende: (nachricht: object, satz: string|null) => void,
 *   notiere: (satz: string) => void,
 *   schmutzig: () => void,
 *   bedient?: () => void,
 * }} umgebung
 */
export function starte(umgebung) {
  sende = umgebung.sende;
  notiere = umgebung.notiere;
  schmutzig = umgebung.schmutzig;
  bedient = umgebung.bedient ?? umgebung.schmutzig;

  const holen = (id) => document.getElementById(id);
  el.wurzel = document.querySelector('.master-sektion');
  if (!el.wurzel) return;
  for (const band of [EqBand.LOW, EqBand.MID, EqBand.HIGH]) {
    el[band] = holen(`master-eq-${band}`);
    el[`${band}-wert`] = holen(`master-eq-${band}-wert`);
    el[`${band}-kill`] = holen(`master-kill-${band}`);
  }
  el.filter = holen('master-filter');
  el['filter-wert'] = holen('master-filter-wert');
  el['filter-typ'] = holen('master-filter-typ');
  el.limiter = holen('master-limiter');
  el.modus = holen('master-ausgang-modus');
  el.drive = holen('master-drive');
  el['drive-wert'] = holen('master-drive-wert');
  el.qualitaet = holen('master-qualitaet');
  el['qualitaet-status'] = holen('master-qualitaet-status');
  el['vor-peak'] = holen('master-vor-peak');
  el['nach-peak'] = holen('master-nach-peak');
  el.reduktion = holen('master-reduktion');
  el.headroom = holen('master-headroom');
  el['limiter-latenz'] = holen('master-limiter-latenz');
  el.iso = holen('master-iso');
  // Der Griff „Ausgang“ und sein Zustandsfeld; fehlt das Feld im HTML, legt es diese Zeile an,
  // hinter Bild und Wort wie am Griff „Tempo“.
  el['ausgang-griff'] = holen('master-ausgang-griff');
  if (el['ausgang-griff']) {
    let zustandsFeld = el['ausgang-griff'].querySelector('output.mg-zustand');
    if (!zustandsFeld) {
      zustandsFeld = document.createElement('output');
      zustandsFeld.className = 'mg-zustand';
      el['ausgang-griff'].append(zustandsFeld);
    }
    el['ausgang-zustand'] = zustandsFeld;
  }

  // Das Messfeld: die Teile je Zeile einmal suchen, Skala und Gitter einmal bauen.
  mess.feld = holen('master-messfeld');
  if (mess.feld) {
    const zeile = (art) => mess.feld.querySelector(`.mm-zeile[data-mm="${art}"]`);
    for (const art of ['vor', 'nach']) {
      mess[art] = {
        fuell: zeile(art)?.querySelector('.mm-fuell'),
        halt: zeile(art)?.querySelector('.mm-halt'),
        zahl: el[`${art}-peak`],
      };
    }
    mess.spiel = { spanne: zeile('spiel')?.querySelector('.mm-spanne'), decke: zeile('spiel')?.querySelector('.mm-decke'), zahl: el.headroom };
    mess.schutz = { fuell: zeile('schutz')?.querySelector('.mm-fuell'), zahl: el.reduktion };
    baueMessSkala();
    // „Spitzen quittieren“ löscht die Spitzen der Engine (`index.js`); die gehaltene Marke hier geht mit.
    holen('peaks-zuruecksetzen')?.addEventListener('click', () => {
      halter.vor = leererHalter();
      halter.nach = leererHalter();
    });
  }

  // ── Spitzen per Klick auf die Anzeige
  //
  // Wer eine gehaltene Spitze sieht, greift nach ihr: Die Zahlen „Vor“ und „Nach“ im Messfeld und
  // die Zahl unter dem Summenpegel quittieren selbst — mit Maus, Enter oder Leertaste. Dieselbe
  // Funktion wie der Knopf „Spitzen quittieren“: Sein `click` läuft, mit beiden Hörern (Engine in
  // `index.js`, Halter hier); ist er gesperrt (keine Leitung), geschieht nichts.
  const quittierKnopf = holen('peaks-zuruecksetzen');
  for (const anzeige of [el['vor-peak'], el['nach-peak'], holen('master-zahl')]) {
    if (!anzeige || !quittierKnopf) continue;
    anzeige.setAttribute('role', 'button');
    anzeige.tabIndex = 0;
    anzeige.setAttribute('aria-label', 'Spitzen quittieren');
    anzeige.title = 'Spitzen quittieren';
    anzeige.classList.add('spitzen-quittieren');
    const quittiere = () => { if (!quittierKnopf.disabled) quittierKnopf.click(); };
    anzeige.addEventListener('click', quittiere);
    anzeige.addEventListener('keydown', (ereignis) => {
      if (ereignis.key !== 'Enter' && ereignis.key !== ' ') return;
      ereignis.preventDefault();
      quittiere();
    });
  }

  // ── Die zwei Griffe des Kompaktprofils
  //
  // Verdrahtet werden sie immer, auch wenn sie gerade `display: none` tragen.
  // Dieselbe Begründung wie bei `eq-mehr-griff` im Deck (`index.js`).
  ruesteKlappe(holen('master-ausgang-griff'), holen('master-ausgang-klappe'));
  ruesteKlappe(holen('master-eq-griff'), holen('master-eq-klappe'));
  // „Ausgang“ steht in der Griffzeile am Fuss der Karte und gilt bei jeder Deckzahl;
  // die Zeile hält ihn mit den vier Klappen im Wechsel.
  ruesteGriffzeile(document.querySelector('.master-griffzeile'));

  el.modus?.addEventListener('change', () => {
    stand.modus = el.modus.value;
    schmutzig();
    sende(setMasterAusgang(neueId(), stand.modus, stand.driveDb, stand.qualitaet), null);
  });
  el.drive?.addEventListener('input', () => {
    stand.driveDb = Number(el.drive.value);
    bedient();
    sende(setMasterAusgang(neueId(), stand.modus, stand.driveDb, stand.qualitaet), null);
  });
  el.qualitaet?.addEventListener('change', () => {
    stand.qualitaet = el.qualitaet.value;
    schmutzig();
    sende(setMasterAusgang(neueId(), stand.modus, stand.driveDb, stand.qualitaet), null);
  });

  for (const band of [EqBand.LOW, EqBand.MID, EqBand.HIGH]) {
    const regler = el[band];
    ruesteDrehregler(regler);
    ruesteRad(regler);
    regler?.addEventListener('input', () => {
      stand.eq[band] = Number(regler.value) / 1000;
      // Hand am Regler heisst: Der gemerkte Rückweg der Kill-Taste ist
      // veraltet — für Ziehen, Rad und Pfeiltasten gleichermassen.
      stand.killMerk[band] = null;
      bedient();
      sendeBand(band);
    });
    // Doppelklick auf neutral, die übliche Geste am Mixer.
    regler?.addEventListener('dblclick', () => setzeBand(band, 0.5));
    // Die Kill-Taste. Kein neuer Befehl: dasselbe `setMasterEq` mit 0
    // beziehungsweise mit dem gemerkten Wert.
    el[`${band}-kill`]?.addEventListener('click', () => {
      const steht = stand.killMerk[band];
      if (steht === null) {
        const vorher = stand.eq[band];
        setzeBand(band, 0);
        stand.killMerk[band] = vorher;
      } else {
        setzeBand(band, steht);
      }
    });
  }

  ruesteDrehregler(el.filter);
  ruesteRad(el.filter);
  el.filter?.addEventListener('input', () => {
    stand.filter = Number(el.filter.value) / 1000;
    bedient();
    sendeFilter();
  });
  el.filter?.addEventListener('dblclick', () => {
    stand.filter = 0;
    if (el.filter) el.filter.value = '0';
    schmutzig();
    sendeFilter();
  });
  bebildere(el['filter-typ'], FILTER_BILDER);
  el['filter-typ']?.addEventListener('change', () => {
    stand.filterTyp = el['filter-typ'].value;
    schmutzig();
    sendeFilter();
    notiere(`Master: Filter ${filterText(stand.filter, stand.filterTyp)}`);
  });

  el.iso?.addEventListener('change', () => {
    stand.isolator = el.iso.checked;
    notiere(`Master: ${stand.isolator ? 'Isolator' : 'EQ-Modus'}`);
    // Alle drei neu schicken, damit die geänderte Kurve sofort gilt.
    for (const band of [EqBand.LOW, EqBand.MID, EqBand.HIGH]) sendeBand(band);
    schmutzig();
  });

  el.limiter?.addEventListener('change', () => {
    stand.limiter = Number(el.limiter.value);
    schmutzig();
    sende(setLimiter(neueId(), stand.limiter), null);
    notiere(
      stand.limiter === 0
        ? (stand.modus === 'legacy' ? 'Master: Legacy-Limiter aus' : 'Master: transparenter Grundschutz −1 dBFS')
        : `Master: Limiter ${LIMITER_STUFEN[stand.limiter]} unter der Decke`,
    );
  });
}

/**
 * Übernimmt, was die Engine als laufende Mischung meldet.
 *
 * Ohne das schriebe die Oberfläche nach jedem Neuladen ihre eigenen Vorgaben in
 * eine laufende Engine.
 *
 * @param {any} m
 */
export function uebernimmMischung(m) {
  if (!m || !el.wurzel) return;
  if (Array.isArray(m.masterEq)) {
    const bandes = [EqBand.LOW, EqBand.MID, EqBand.HIGH];
    for (const [i, band] of bandes.entries()) {
      const u = m.masterEq[i];
      if (!Number.isFinite(u)) continue;
      stand.eq[band] = u;
      stand.killMerk[band] = null;
      if (el[band]) el[band].value = String(Math.round(u * 1000));
    }
  }
  if (typeof m.masterIsolator === 'boolean') {
    stand.isolator = m.masterIsolator;
    if (el.iso) el.iso.checked = m.masterIsolator;
  }
  if (Number.isFinite(m.masterFilter)) {
    stand.filter = m.masterFilter;
    if (el.filter) el.filter.value = String(Math.round(m.masterFilter * 1000));
  }
  if (Number.isFinite(m.masterGuete)) stand.guete = m.masterGuete;
  if (typeof m.masterFilterTyp === 'string') {
    stand.filterTyp = m.masterFilterTyp;
    stelleWahl(el['filter-typ'], stand.filterTyp);
  }
  if (Number.isFinite(m.limiter)) {
    stand.limiter = m.limiter;
    stelleWahl(el.limiter, String(m.limiter));
  }
  if (['transparent', 'saturator', 'clipper', 'legacy'].includes(m.masterModus)) {
    stand.modus = m.masterModus;
    stelleWahl(el.modus, stand.modus);
  }
  if (Number.isFinite(m.masterDriveDb)) {
    stand.driveDb = m.masterDriveDb;
    if (el.drive) el.drive.value = String(stand.driveDb);
  }
  if (['standard', 'oversampled4x'].includes(m.masterQualitaet)) {
    stand.qualitaet = m.masterQualitaet;
    stelleWahl(el.qualitaet, stand.qualitaet);
  }
}

/**
 * Zeichnet den Block. Wird aus der einen Schleife von `index.js` gerufen, nicht
 * aus einer eigenen.
 *
 * @param {boolean} bedienbar
 * @param {any} audio der zuletzt gemeldete `status.audio`, oder null
 */
export function zeichne(bedienbar, audio) {
  if (!el.wurzel) return;
  const felder = [
    el[EqBand.LOW], el[EqBand.MID], el[EqBand.HIGH],
    el.filter, el['filter-typ'], el.limiter, el.iso, el.modus, el.qualitaet,
  ];
  // Nur bei Aenderung schreiben.
  const aus = (feld, wert) => { if (feld && feld.disabled !== wert) feld.disabled = wert; };
  for (const feld of felder) aus(feld, !bedienbar);
  aus(el.drive, !bedienbar || !['saturator', 'clipper'].includes(stand.modus));
  setzeText(el['drive-wert'], `+${zahl(stand.driveDb, 1)} dB`);
  setzeText(el.limiter?.options[0], stand.modus === 'legacy' ? 'aus' : 'Grundschutz');
  // Das Messfeld: zwei Balken, ein Balken von rechts, vier Zahlen.
  zeichneMessfeld(audio);
  zeichneAusgangsGriff(audio);
  // Headroom: Abstand der gehaltenen True-Peak-Spitze zum Limiterziel. Die
  // Spitze ist dieselbe Messung (`masterAusgang.truePeak4x.gehalten`); das Ziel ist
  // die Decke aus `audio/master.rs` — −1 dBTP (Decke 0,891) minus der gewählten
  // Stufe aus `LIMITER_STUFEN_DB`.
  if (el.headroom) {
    const tp = audio?.masterAusgang?.truePeak4x?.gehalten;
    const spitze = Array.isArray(tp) ? Math.max(tp[0] ?? 0, tp[1] ?? 0) : 0;
    const stufe = Number(el.limiter?.value) || 0;
    const zielDb = -1 - (stufe > 0 ? [0, 3, 6, 9, 12, 15][stufe - 1] ?? 0 : 0);
    const mitDecke = stand.modus !== 'legacy';
    zeichneHeadroom(mitDecke && spitze > 0 ? 20 * Math.log10(spitze) : null, zielDb, mitDecke);
  }
  if (el['qualitaet-status']) {
    const ist = ['standard', 'oversampled4x'].includes(audio?.masterQualitaet)
      ? audio.masterQualitaet
      : 'standard';
    const wechselt = audio?.masterQualitaetswechsel === true;
    const aktiv = audio?.masterOversamplingAktiv === true;
    const ms = audio?.oversamplingLatenzMs ?? 0;
    const sollText = stand.qualitaet === 'oversampled4x' ? '4\u00d7' : '1\u00d7';
    let erklaerung = '';
    let qualitaetText;
    if (wechselt) {
      qualitaetText = `Wechsel zu ${sollText}`;
      erklaerung = `Wechsel zu ${sollText} l\u00e4uft. Der Abschluss ist noch nicht best\u00e4tigt.`;
    } else if (aktiv) {
      qualitaetText = `4\u00d7 best\u00e4tigt \u00b7 +${zahl(ms, 1)} ms`;
    } else if (ist === 'oversampled4x') {
      qualitaetText = '4\u00d7 bereit \u00b7 inaktiv';
      erklaerung = '4\u00d7 ist best\u00e4tigt, im aktuellen Modus aber inaktiv. Saturator und Clipper nutzen 4\u00d7; Transparent und Legacy bleiben unver\u00e4ndert.';
    } else {
      qualitaetText = '1\u00d7 best\u00e4tigt \u00b7 \u00b10 ms';
    }
    setzeText(el['qualitaet-status'], qualitaetText);
    if (el['qualitaet-status'].title !== erklaerung) el['qualitaet-status'].title = erklaerung;
    if (el.wurzel.dataset.qualitaetswechsel !== String(wechselt)) el.wurzel.dataset.qualitaetswechsel = String(wechselt);
  }

  for (const band of [EqBand.LOW, EqBand.MID, EqBand.HIGH]) {
    const u = stand.eq[band];
    const ablesung = bandText(u);
    const feld = el[`${band}-wert`];
    setzeText(feld, ablesung);
    const kill = el[`${band}-kill`];
    if (kill) {
      // Die Kill-Taste ist nur im Isolator-Modus ein Kill. Im EQ-Modus
      // wären es −26 dB, und ein Knopf, der etwas anderes tut, als er
      // heisst, ist schlimmer als einer, der fehlt.
      aus(kill, !bedienbar || !stand.isolator);
      if (kill.getAttribute('aria-pressed') !== String(u <= 0)) kill.setAttribute('aria-pressed', String(u <= 0));
    }
    const spalte = el[band]?.closest('.knopf-band');
    if (spalte && spalte.dataset.kill !== String(u <= 0)) spalte.dataset.kill = String(u <= 0);
  }

  if (el['filter-wert']) {
    setzeText(el['filter-wert'], filterText(stand.filter, stand.filterTyp));
  }

  // Die Latenz der Ausgangsstufe, sichtbar. Sie kommt aus der Engine und nicht aus
  // einer hier hingeschriebenen 1,5 — bei 44,1 kHz sind es 1,497 ms, und die Anzeige
  // soll sagen, was die Leitung tut.
  if (el['limiter-latenz']) {
    const ms = audio?.limiterLatenzMs ?? 0;
    setzeText(el['limiter-latenz'], ms > 0
      ? `Vorlauf +${zahl(ms, 1)} ms`
      : 'Vorlauf ±0 ms');
  }

  zeichneDrehregler(el.wurzel.querySelectorAll('.dreh'));
}
