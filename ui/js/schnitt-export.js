/**
 * Die Exportkarte des Schnitts.
 *
 * Sie sammelt Wünsche und sendet nichts selbst. Was auf die Leitung geht, baut `schnitt.js` mit seiner `nutzlast()`; diese Datei
 * liefert nur den `umfang` — Bereich, Klangziel, Stems, Format, Cue-Sheet.
 */

import { uebertrageKopie } from './export-kopie.js';
import { baueExportfamilie, pruefungText } from './export-familie.js';
import { ruesteExportBereich } from './export-bereich.js';
import {masterAuftragText} from './schnitt-master-stand.js';
import {dateivorschauStandText} from './dateivorschau-stand.js';
import { Phase, istEnde, laufzeileText } from './schnitt-export-stand.js';
import {taktSpanneSekunden} from './schnitt-uhr.js';
import {
  ergebnisBeleg, ergebnisKopf, dateiZeile, dateiName, istTon, neueKopie, kopieLaedt, kopieAbgebrochen, kopieFehler, kopieEnde,
  kopieText, KopiePhase,
} from './export-ergebnis-stand.js';

/** Die Elemente der Karte. Einmal beim Rüsten geholt. */
const el = {};

/** Die Haken nach `schnitt.js` — siehe [`ruesteExport`]. */
let haken = null;

/** Der zuletzt gemeldete Anteil, damit die Zeile nicht zurückspringt. */
let laeuft = false;
let geplanterName = null, ergebnisGeneration = 0;

/** Was die Karte zuletzt bestellt hat — Ziel und Bereich, gegen die das Ergebnis der Engine gelesen wird. */
let letzterWunsch = null;

/** Wo der Fokus herkam, damit Esc ihn zurückgibt. */
let herkunft = null;

// ── Die Karte auf und zu ─────────────────────────────────────────────────

export function karteOffen() {
  return !!el.schirm && el.schirm.getBoundingClientRect().height > 0;
}

/**
 * Öffnet oder schliesst die Karte.
 *
 * Die Geschwister werden `inert`, nicht nur überdeckt: Sonst wandert der
 * Tabulator hinter die Karte, und ein Klick auf eine Kachel dahinter ändert die
 * Fläche, während man ihren Export einstellt. Wort für Wort dieselbe Bauart wie
 * die Projektkarte.
 */
export function schalteKarte(an) {
  const schirm = el.schirm;
  if (!schirm) return;
  const soll = an === undefined ? !karteOffen() : !!an;
  for (const geschwister of document.body.children) {
    if (geschwister !== schirm) geschwister.inert = soll;
  }
  if (soll) {
    herkunft = document.activeElement;
    schirm.hidden = false;
    frischeKarte();
    el.schliessen?.focus();
  } else {
    schirm.hidden = true;
    if (herkunft?.isConnected) herkunft.focus();
    herkunft = null;
  }
}

/**
 * Öffnet die Karte mit einem vorgegebenen Bereich — der Zeitbereich der Fläche.
 *
 * „Von Takt … bis Takt …“ ist danach gewählt und ausgefüllt. Die eine Umrechnung bleibt, wo sie steht: Die
 * Felder zählen ab 1 wie das Lineal, `bereichAusKarte` rechnet beim Senden zurück; hier wird nur dieselbe Zählung
 * hineingeschrieben.
 *
 * @param {number} vonTakt Anfang, ab 0 gezählt wie im Modell.
 * @param {number} bisTakt Ende, ab 0 gezählt.
 */
export function bereichVorgeben(vonTakt, bisTakt) {
  if (!el.schirm || !el.von || !el.bis) return;
  schalteKarte(true);
  const zahl = (x) => String(Math.round((x + 1) * 10000) / 10000);
  el.von.value = zahl(vonTakt);
  el.bis.value = zahl(bisTakt);
  el.bis.dataset.beruehrt = 'true';
  setzeArt('takte');
  zeigeRuhende();
}

// ── Was gerade wählbar ist ───────────────────────────────────────────────

/**
 * Trägt Marken, Auswahl und Flächenlänge in die Karte ein.
 *
 * Jedes Mal beim Öffnen, nicht beim Rüsten. Die Fläche ändert sich
 * zwischen zwei Exporten; eine Markenliste vom Seitenstart wäre eine
 * Behauptung über einen Zustand von vorhin.
 */
function frischeKarte() {
  if (!laeuft) { geplanterName = haken?.exportName?.() ?? null; ergebnisGeneration++; if (el.vorab) delete el.vorab.dataset.nachExport; }
  const m = haken?.modell?.() ?? { marken: [], regionen: [], clips: [] };
  const marken = Array.isArray(m.marken) ? m.marken : [];

  // Die zwei Markenlisten. Der Text ist „Takt N · Name", damit zwei
  // gleichnamige Marken unterscheidbar bleiben.
  for (const feld of [el.markeVon, el.markeBis]) {
    if (!feld) continue;
    const vorher = feld.value;
    feld.textContent = '';
    for (const [i, k] of marken.entries()) {
      const o = document.createElement('option');
      o.value = String(i);
      o.textContent = `Takt ${(k.takt + 1).toFixed(2).replace(/\.?0+$/, '')}`
        + (k.name ? ` · ${k.name}` : '');
      feld.append(o);
    }
    if (vorher && feld.querySelector(`option[value="${vorher}"]`)) feld.value = vorher;
  }
  if (el.markeVon && el.markeBis && marken.length >= 2) {
    if (el.markeVon.value === el.markeBis.value) {
      el.markeVon.value = '0';
      el.markeBis.value = String(marken.length - 1);
    }
  }
  // Zwischen zwei Marken geht erst ab zwei Marken.
  const zweiMarken = marken.length >= 2;
  if (el.markenRadio) el.markenRadio.disabled = !zweiMarken;
  if (el.cueText) {
    el.cueText.textContent = marken.length
      ? `(${marken.length} ${marken.length === 1 ? 'Marke' : 'Marken'})`
      : '(keine Marke gesetzt — die Datei bekommt einen Eintrag)';
  }

  // Die Regionen. Dieselbe Bauart wie die Markenliste darüber, und aus demselben
  // Grund jedes Mal neu: Eine Liste vom Seitenstart wäre eine Behauptung über einen
  // Zustand von vorhin.
  const regionen = Array.isArray(m.regionen) ? m.regionen : [];
  if (el.regionWahl) {
    const vorher = el.regionWahl.value;
    el.regionWahl.textContent = '';
    for (const [i, r] of regionen.entries()) {
      const o = document.createElement('option');
      o.value = String(i);
      o.textContent = `${r.name} · Takt ${taktWort(r.vonTakt)} bis ${taktWort(r.bisTakt)}`;
      el.regionWahl.append(o);
    }
    if (vorher && el.regionWahl.querySelector(`option[value="${vorher}"]`)) {
      el.regionWahl.value = vorher;
    }
  }
  if (el.regionRadio) el.regionRadio.disabled = regionen.length === 0;
  if (el.regionText) {
    el.regionText.textContent = regionen.length
      ? `(${regionen.length} ${regionen.length === 1 ? 'Region' : 'Regionen'})`
      : '(keine Region angelegt — R legt eine über die Auswahl)';
  }

  // Die Auswahl.
  const aus = haken?.auswahlBereich?.() ?? null;
  if (el.auswahlRadio) el.auswahlRadio.disabled = !aus;
  if (el.auswahlText) {
    el.auswahlText.textContent = aus
      ? `(Takt ${taktWort(aus.vonTakt)} bis ${taktWort(aus.bisTakt)})`
      : '(kein Clip gewählt)';
  }

  // Die Zahlenfelder auf die Fläche voreinstellen, solange sie unberührt
  // sind. Sie zählen ab 1, wie das Lineal und wie die Markenliste
  // darüber — das Protokoll zählt ab 0, und die Umrechnung steht an genau
  // einer Stelle (`bereichAusKarte`).
  const ende = haken?.flaecheEnde?.() ?? 4;
  if (el.bis && !el.bis.dataset.beruehrt) el.bis.value = String(runde(ende + 1));

  const art = gewaehlteArt();
  if ((art === 'auswahl' && !aus)
    || (art === 'marken' && !zweiMarken)
    || (art === 'region' && !regionen.length)) {
    setzeArt('ganz');
  }
  frischeStemWahl();
  zeigeRuhende();
  zeigeZielHinweis();
  frischeMasterStand();
  // Was läuft, bleibt stehen: Das Schliessen der Karte bricht nichts ab, und beim Wiederöffnen steht der Lauf noch da — mit
  // seinem Balken und seinem „Abbrechen“.
  if (!laeuft) {
    if (el.liste) el.liste.textContent = '';
    if (el.warnung) el.warnung.textContent = '';
    if (el.kopf) el.kopf.textContent = '';
    if (el.lauf) el.lauf.hidden = true;
  }
  haken?.zeigeStand?.();
}

/** Ein Takt als Anzeigewort — die Oberfläche zählt ab 1, das Modell ab 0. */
function taktWort(takt) {
  return (takt + 1).toFixed(2).replace(/\.?0+$/, '');
}

function runde(x) {
  return Math.round(x * 100) / 100;
}

function gewaehlteArt() {
  const an = document.querySelector('input[name="schnitt-export-bereich"]:checked');
  return an instanceof HTMLInputElement ? an.value : 'ganz';
}

function setzeArt(wert) {
  for (const k of document.querySelectorAll('input[name="schnitt-export-bereich"]')) {
    if (k instanceof HTMLInputElement) k.checked = k.value === wert;
  }
}

/**
 * Blasst die Felder aus, deren Auswahlknopf nicht steht.
 *
 * Blass statt weg. Wer die Taktfelder sucht, findet sie an derselben
 * Stelle wieder; ein Feld, das beim Umschalten verschwindet, lässt die
 * Karte springen und die Knöpfe darunter wandern.
 */
function zeigeRuhende() {
  const art = gewaehlteArt();
  if (el.markenZeile) el.markenZeile.dataset.ruht = String(art !== 'marken');
  if (el.regionZeile) el.regionZeile.dataset.ruht = String(art !== 'region');
  if (el.takteZeile) el.takteZeile.dataset.ruht = String(art !== 'takte');
  zeigeVorab();
}

/**
 * Der eine Satz, den Mastermix und Stems zusammen brauchen.
 *
 * Nur der Gesamtmix läuft durch das Pult; Stems werden vor der gemeinsamen Nichtlinearität abgegriffen
 * und bleiben Schnittmix. Wer beides wählt, bekommt eine Datei mit Pult und Stems ohne — das ist gewollt und
 * steht trotzdem hier, damit niemand die Summe der Stems gegen die Masterdatei hält und einen Fehler sucht.
 */
function zeigeZielHinweis() {
  frischeMasterStand();
  if (!el.zielStems) return;
  const beides = el.zielMaster?.checked === true && el.stems?.checked === true;
  el.zielStems.textContent = beides
    ? 'Die Stems bleiben Schnittmix: Nur die Mischung läuft durch das Pult, die Summe der Stems ist nicht die Masterdatei.'
    : '';
}

/**
 * Der gewählte Bereich in Takten — oder `null` für die ganze Fläche.
 *
 * Geklemmt wird in der Engine, nicht hier. Was hier steht, ist nur die
 * Umrechnung von Bedienung nach Zahlen.
 */
function bereichAusKarte() {
  const art = gewaehlteArt();
  if (art === 'ganz') return null;
  if (art === 'auswahl') return haken?.auswahlBereich?.() ?? null;
  if (art === 'marken') {
    const marken = haken?.modell?.().marken ?? [];
    const a = marken[Number(el.markeVon?.value)];
    const b = marken[Number(el.markeBis?.value)];
    if (!a || !b) return null;
    const von = Math.min(a.takt, b.takt);
    const bis = Math.max(a.takt, b.takt);
    return von === bis ? null : { vonTakt: von, bisTakt: bis };
  }
  if (art === 'region') {
    // Die Region trägt ihre beiden Zahlen selbst. Keine Umrechnung wie
    // bei den Taktfeldern: Sie steht im Modell in derselben Zählung wie das
    // Protokoll, ab 0 — angezeigt wird ab 1, wie überall.
    const r = (haken?.modell?.().regionen ?? [])[Number(el.regionWahl?.value)];
    return r ? { vonTakt: r.vonTakt, bisTakt: r.bisTakt } : null;
  }
  // Von Hand: die Oberfläche zählt ab Takt 1, das Protokoll ab 0.
  // Die eine Stelle, an der umgerechnet wird — die Markenliste darüber
  // zeigt aus demselben Grund `takt + 1` an und gibt `takt` weiter.
  const von = Number(el.von?.value);
  const bis = Number(el.bis?.value);
  if (!Number.isFinite(von) || !Number.isFinite(bis)) return null;
  return { vonTakt: Math.max(0, von - 1), bisTakt: bis - 1 };
}

// ── Senden und melden ────────────────────────────────────────────────────

/** Namen sind eine Vorschau der vorhandenen Engine-Vorlage, kein fertiger Dateibeleg. */
function geplanterDateiname(name, vorlage, bereich, format) {
  const zahl = t => !Number.isFinite(t) ? 'x' : Math.abs(t - Math.round(t)) < 1e-6
    ? String(Math.round(t)) : t.toFixed(2).replace('.', '_');
  const teil = bereich ? '-t'+zahl(bereich.vonTakt)+'-'+zahl(bereich.bisTakt) : '';
  const roh = (vorlage || '{projekt}{spur}{bereich}').replaceAll('{projekt}', name)
    .replaceAll('{spur}', '').replaceAll('{bereich}', teil);
  const stamm = Array.from(roh, c => /[a-zA-Z0-9_-]/.test(c) ? c : '_').join('')
    .slice(0,64).replace(/^_+|_+$/g,'') || 'schnitt';
  return stamm+'.'+format;
}
function zeigeVorab() {
  el.bereichBild?.zeichne();
  if (!el.vorab || laeuft) return;
  if (!geplanterName) geplanterName = haken?.exportName?.() ?? null;
  const bereich = bereichAusKarte(), art = gewaehlteArt(), m = haken?.modell?.();
  const von = bereich?.vonTakt ?? 0, bis = bereich?.bisTakt ?? haken?.flaecheEnde?.();
  const kanten = [...(m?.clips ?? []), ...(m?.gruppen ?? [])].map(c => c.startTakt + c.laengeTakte);
  const ende = Math.max(0,...kanten);
  const vonPlan = Math.min(ende,Math.max(0,von)), bisPlan = Math.min(ende,Math.max(0,bis));
  const gueltig = Number.isFinite(von) && Number.isFinite(bis) && bis > von
    && kanten.every(Number.isFinite) && Number.isFinite(ende) && bisPlan > vonPlan
    && (art === 'ganz' || !!bereich);
  const region = art === 'region' ? m?.regionen?.[Number(el.regionWahl?.value)]?.name : '';
  const wahl = gueltig ? (art === 'ganz' ? 'Ganze Fläche' : (region || 'Gewählter Bereich'))
    + ' · Takt '+taktWort(von)+' bis '+taktWort(bis) : 'Bereich ungültig oder unbekannt';
  let dauer = 'Dauer unbekannt';
  if (gueltig && m && (Array.isArray(m.tempoKarte) || (Number.isFinite(m.tempo) && m.tempo > 0))) {
    try {
      // Anzeige schaetzen; die framegenaue Klemmung bleibt in der Engine.
      const s = taktSpanneSekunden(vonPlan,bisPlan-vonPlan,m);
      if (Number.isFinite(s) && s > 0) dauer='ca. '+s.toFixed(1).replace('.',',')+' s';
    }
    catch { /* Ungültige Projektzeit bleibt unbekannt. */ }
  }
  const format = el.format?.value === 'flac' ? 'flac' : 'wav';
  const datei = geplanterName ? geplanterDateiname(geplanterName,el.vorlage?.value?.trim(),bereich,format) : 'Name noch unbekannt';
  const kopf = el.vorab.dataset?.nachExport === 'ja' ? 'Nächster Export: ' : 'Geplant: ';
  el.vorab.textContent = kopf+datei+(el.stems?.checked === true ? ' · zusätzlich Stems der hörbaren Spuren' : '')
    +' · '+wahl+' · '+dauer+(el.fahne?.checked === true ? ' vor Nachlauf' : '');
}
function baueVorab() {
  const anker = el.format?.closest('.export-zeile') ?? el.format?.parentElement;
  if (!anker || document.getElementById('schnitt-export-vorab')) return;
  el.vorab = document.createElement('p');el.vorab.id='schnitt-export-vorab';el.vorab.className='karte-hinweis';
  anker.after(el.vorab);
}
async function zeigeDateiraten(dateien, zeilen, generation) {
  for (let i=0;i<dateien.length;i++) {
    if (generation !== ergebnisGeneration) return;
    const d=dateien[i], z=zeilen[i];
    if (!z || !/\.(wav|flac)$/i.test(String(d.pfad))) continue;
    let rate=null;
    try { rate=await haken?.dateiRate?.(d.pfad); } catch { /* Fehlender Dateibeleg bleibt unbekannt. */ }
    if (generation !== ergebnisGeneration) return;
    const dauer = d.dauerS > 0 ? Number(d.dauerS).toFixed(1)+' s' : '—';
    z.textContent = dauer+(Number.isInteger(rate) && rate > 0 ? ' · '+String(rate/1000).replace('.',',')+' kHz' : ' · Abtastrate unbekannt');
  }
}

function starte() {
  if (!haken?.exportieren) return;
  if (!geplanterName) geplanterName = haken?.exportName?.() ?? null;
  if (el.vorab) delete el.vorab.dataset.nachExport;
  zeigeVorab();
  ergebnisGeneration++;
  const umfang = {
    bereich: bereichAusKarte(),
    stems: el.stems?.checked === true,
    ...stemAuswahl(),
    format: el.format?.value === 'flac' ? 'flac' : 'wav',
    cueSheet: el.cue?.checked === true,
    wavInfo: el.wavInfo?.checked === true,
    ordnerJeExport: el.ordnerJeExport?.checked === true,
    // Familienmanifest nur auf Wunsch.
    familie: el.familie?.checked === true,
    marken: haken.modell?.().marken ?? [],
    // ── Das Ausgabeformat
    zielrate: Number(el.rate?.value) || 0,
    bitformat: el.bits?.value || 'float32',
    dither: el.dither?.checked === false ? 'aus' : 'auto',
    namensvorlage: el.vorlage?.value?.trim() || '',
    fahne: el.fahne?.checked === true,
    // ── Das Klangziel
    //
    // Vorgabe Schnittmix, und `protocol.js` lässt genau diesen Wert aus dem Befehl weg: Wer die Wahl nicht
    // anfasst, schickt den Schnittmix. Für 'mastermix' ergänzt der gemeinsame Auftrag den zuvor ausdrücklich
    // bestätigten Masterstand; Vorhören und Export verwenden dieselbe vollständige Momentaufnahme.
    ziel: el.zielMaster?.checked === true ? 'mastermix' : 'schnittmix',
  };
  if (el.liste) el.liste.textContent = '';
  if (el.warnung) el.warnung.textContent = '';
  if (el.kopf) el.kopf.textContent = '';
  letzterWunsch = { ziel: umfang.ziel, bereich: umfang.bereich, familie: umfang.familie };
  laeuft = true;
  zeigeFortschritt(0, null);
  if (el.start) el.start.disabled = true;
  // Ein Auftrag, der nicht hinausging, ist keiner. Dann läuft nichts, und die Karte darf nicht „beschäftigt“ stehen
  // bleiben, bis jemand die Seite neu lädt — sie nennt den Grund und gibt den Start frei.
  const lies = (antwort) => {
    if (antwort && typeof antwort.grund === 'string') {
      zeigeFehler(antwort.grund, 'Nicht gesendet');
      if (el.lauf) el.lauf.hidden = true;
    }
  };
  const antwort = haken.exportieren(umfang, geplanterName);
  // Die Antwort kann ein Versprechen sein: Sichert die Fläche gerade selbst, wartet der Auftrag darauf — die Karte steht
  // solange auf „läuft“ (ihr Start ist gesperrt), und eine Absage kommt danach mit demselben Grund an.
  if (antwort && typeof antwort.then === 'function') {
    antwort.then(lies, (fehler) => lies({ grund: String(fehler?.message ?? fehler) }));
  } else lies(antwort);
}

/**
 * Bringt eine Zeile der Karte ueber den klebenden Fuss. Der Fuss sitzt am unteren Rand der Karte und deckt, was darunter liegt: die
 * Laufzeile nach dem Start und die Absage. `scroll-padding-bottom` an der Karte haelt die Fusshoehe frei (gemessen in `messeFuss`),
 * und `nearest` rollt nur, wenn es noetig ist: Was schon im Bild steht, bleibt, wo es steht.
 */
function zeigeImBild(element) {
  if (!element || element.hidden) return;
  messeFuss();
  element.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
}

/** Misst den Fuss der Karte und gibt seine Hoehe an `scroll-padding-bottom` weiter (`--export-fuss`) — nie eine feste Zahl. */
function messeFuss() {
  const karte = el.schirm?.querySelector('.kuerzel-karte');
  const fuss = el.schirm?.querySelector('.export-fuss');
  if (!karte || !fuss) return;
  const hoehe = Math.ceil(fuss.getBoundingClientRect().height);
  if (hoehe > 0) karte.style.setProperty('--export-fuss', `${hoehe + 8}px`);
}

/**
 * Er darf springen, und das ist Absicht. Die Ereignisse dürfen
 * verlorengehen — der Rückkanal fasst acht. Ein Balken, der auf jedes
 * fehlende Zwischenstück wartete, stünde still, obwohl gerechnet wird.
 */
export function zeigeFortschritt(anteil, spur, frames, framesGesamt) {
  if (!laeuft) return;
  const p = Math.max(0, Math.min(1, Number(anteil) || 0));
  const warVersteckt = !!el.lauf && el.lauf.hidden;
  if (el.lauf) el.lauf.hidden = false;
  if (el.fuellung) el.fuellung.style.width = `${(p * 100).toFixed(1)}%`;
  el.balken?.setAttribute('aria-valuenow', String(Math.round(p * 100)));
  if (el.laufzeile) {
    // Die Frames stehen daneben, nicht statt des Anteils. Der Anteil umfasst auch das Rechnen; die Frames sind das, was
    // wirklich auf der Platte steht — jede Zahl trägt ihren Namen („Fortschritt“, „Frames geschrieben“) und die grosse ihre
    // Tausendertrennung: `laufzeileText` in `schnitt-export-stand.js`.
    el.laufzeile.textContent = laufzeileText(p, spur, frames, framesGesamt);
  }
  // Die Laufzeile entsteht beim ersten Fortschritt am Ende des Inhalts, unter dem Fuss: einmal ins Bild holen (nicht bei jedem Prozent —
  // wer hochgerollt hat, um etwas zu lesen, wird nicht zurückgeholt) und erst, wenn die Zeile gesetzt ist.
  if (warVersteckt) zeigeImBild(el.lauf);
}

/**
 * Das Ergebnis: Dateien, Dauer, Spitze.
 *
 * Die Warnung nennt eine Zahl, keine Haltung. „Übersteuert" allein
 * sagt niemandem, wie viel zu senken ist; der Master, der die lauteste
 * Datei genau auf 0 dBFS brächte, ist der jetzige minus ihrer Spitze.
 */
export function zeigeErgebnis(ereignis) {
  laeuft = false;
  if (el.start) el.start.disabled = false;
  if (el.lauf) el.lauf.hidden = false;
  if (el.fuellung) el.fuellung.style.width = '100%';
  el.balken?.setAttribute('aria-valuenow', '100');
  // „Fertig“ folgt der bestätigten Dateiliste der Engine: Erst wenn jede Tondatei ihren Beleg von der Platte hat, heisst
  // es „Fertig“. Fehlt ein Beleg, heisst es „Geschrieben, aber nicht bestätigt“.
  const beleg = ergebnisBeleg(ereignis);
  if (el.laufzeile) {
    el.laufzeile.textContent = beleg.alt || beleg.bestaetigt ? 'Fertig' : 'Geschrieben, aber nicht bestätigt';
  }
  if (el.lauf) el.lauf.dataset.bestaetigt = String(beleg.bestaetigt);
  if (el.kopf) {
    const kopf = ergebnisKopf(ereignis, letzterWunsch);
    el.kopf.textContent = kopf.text;
    el.kopf.dataset.abweichung = String(kopf.abweichung);
  }

  const generation = ++ergebnisGeneration, zeilen = [];
  const dateien = Array.isArray(ereignis?.dateien) ? ereignis.dateien : [];
  if (el.liste) {
    el.liste.textContent = '';
    for (const d of dateien) {
      const li = document.createElement('li');
      li.className = 'export-zeile-datei';
      const name = document.createElement('span');
      name.className = 'export-datei-name';
      name.textContent = String(d.pfad).split(/[\\/]/).pop();
      // Der volle Pfad, wo die Engine geschrieben hat — für den Vorleser und den Zeiger, die Zeile bleibt kurz.
      name.setAttribute('aria-label', `${name.textContent} · liegt in ${String(d.pfad)}`);
      const dauer = document.createElement('span');
      dauer.className = 'export-datei-zahl';
      if (beleg.alt) {
        dauer.textContent = d.dauerS > 0 ? `${Number(d.dauerS).toFixed(1)} s` : '—';
        if (/\.(wav|flac)$/i.test(String(d.pfad))) dauer.textContent += ' · Abtastrate wird gelesen …';
        zeilen.push(dauer);
      } else {
        // Der Beleg trägt Länge, Rate und Kanäle — gelesen von der Platte; nachgefragt wird nichts mehr.
        dauer.textContent = dateiZeile(d);
        zeilen.push(null);
      }
      const spitze = document.createElement('span');
      spitze.className = 'export-datei-zahl';
      // Der Boden aus der Engine heisst „still" und nicht „−120 dBFS".
      //
      // Das Pluszeichen wird geschrieben, das Minus kommt von selbst.
      const db = dateiSpitze(d);
      if (db <= -119.5) {
        spitze.textContent = 'still';
      } else if (istBegrenzt(d)) {
        const davor = vorBegrenzung(d);
        spitze.textContent = `${davor > 0 ? '+' : ''}${davor.toFixed(1)} → ${dbText(db)} dBFS`;
      } else {
        spitze.textContent = `${db > 0 ? '+' : ''}${db.toFixed(1)} dBFS`;
      }
      if (db > 0) spitze.dataset.laut = 'true';
      li.append(name, dauer, spitze);
      // Die Kopie ist eine zweite Datei: ein eigener Knopf je bestätigter Tondatei, mit eigenem Satz. „Kopie
      // gespeichert“ steht dort erst nach einem bestätigten Schreiben; sonst „Zum Herunterladen bereit“.
      if (!beleg.alt && istTon(d)) { li.append(baueKopie(d)); li.append(baueWiederimport(d)); }
      if (d.endpruefung) {
        const pruefung = document.createElement('p');
        pruefung.className = 'export-kopie';
        pruefung.textContent = pruefungText(d.endpruefung);
        li.append(pruefung);
      }
      if (letzterWunsch?.familie === true && d.spur == null && /\.wav$/i.test(d.pfad)
          && d.endpruefung?.dekodiert && haken?.kopieAdresse) {
        li.append(baueExportfamilie(d, haken.kopieAdresse(d.pfad)));
      }
      el.liste.append(li);
    }
  }

  if (el.warnung) {
    const nichtBestaetigt = beleg.fehlend.map((f) => `Nicht bestätigt: ${f.grund}.`).join(' ');
    el.warnung.textContent = [nichtBestaetigt, uebersteuertSatz(dateien), ausgabeSatz(dateien)]
      .filter(Boolean).join(' ');
  }
  void zeigeDateiraten(dateien, zeilen, generation);
  geplanterName = null;
  // Die Vorschau nennt ab hier den nächsten Export.
  if (el.vorab) el.vorab.dataset.nachExport = 'ja';
  zeigeVorab();
  // Das Ergebnis (Dateien, Warnung) steht am Ende des Inhalts: ueber den Fuss holen, damit niemand danach suchen muss.
  zeigeImBild(el.warnung?.textContent ? el.warnung : el.liste);
}

/**
 * Der Kasten „Kopie herunterladen“ einer Tondatei: Knopf und Satz. Ohne Beleg gibt es keinen Knopf, nur den Satz, dass
 * nichts Bestätigtes zu kopieren ist.
 */
function baueStemWahl() {
  if (!el.stems || el.stemListe) return;
  const klappe = document.createElement('details');
  const griff = document.createElement('summary'); griff.textContent='Spuren für Stems wählen';
  el.stemListe=document.createElement('div'); el.stemListe.id='schnitt-export-stem-spuren';
  klappe.append(griff,el.stemListe); el.stems.closest('label')?.after(klappe);
}
/**
 * Die Spurwahl der Stems geht nur hinaus, wenn sie etwas abwählt. Alle Spuren gewählt ist die Vorgabe — ohne Liste exportiert
 * die Engine alle klingenden Spuren (`stem_spuren: None`), also dieselben Dateien —, und eine noch nicht gebaute Liste wählt
 * nichts ab.
 */
function stemAuswahl() {
  if (!el.stemListe || el.stems?.checked !== true) return {};
  const kaesten = [...el.stemListe.querySelectorAll('input')];
  if (!kaesten.length || kaesten.every(k => k.checked)) return {};
  return {stemSpuren: kaesten.filter(k => k.checked).map(k => Number(k.value))};
}
function frischeStemWahl() {
  if (!el.stemListe) return;
  const alt = new Map([...el.stemListe.querySelectorAll('input')].map(k=>[Number(k.value),k.checked]));
  el.stemListe.textContent='';
  const m=haken.modell();
  (m.spuren ?? []).forEach((spur,i)=>{
    const label=document.createElement('label'), k=document.createElement('input');
    k.type='checkbox'; k.value=String(i); k.checked=alt.get(i) ?? true;
    label.append(k,' '+(spur.name || 'Spur '+(i+1))+' '); el.stemListe.append(label);
  });
}
function baueWiederimport(d) {
  const box=document.createElement('div'); box.className='export-kopie export-wiederimport';
  const stand=document.createElement('span');stand.setAttribute('role','status');
  stand.textContent=d.bibliothek===true?'In der Bibliothek bestätigt':d.bibliothek===false?'Datei fertig; Bibliothekseintrag fehlt':'Bibliothekseintrag nicht bestätigt';
  box.append(stand);
  if (!haken?.aufDeck || !ergebnisBeleg({ziel:'schnittmix',dateien:[d]}).bestaetigt) return box;
  const deck=document.createElement('select');deck.setAttribute('aria-label','Freies Deck für '+dateiName(d.pfad));
  const knopf=document.createElement('button');knopf.type='button';knopf.className='knopf knopf-still knopf-schmal';knopf.textContent='Auf Deck laden';
  const frische=()=>{
    const vorher=deck.value;deck.textContent='';
    for(const d of haken.freieDecks?.() ?? []) {const o=document.createElement('option');o.value=d.deck;o.textContent='Deck '+d.deck.toUpperCase();deck.append(o);}
    if([...deck.options].some(o=>o.value===vorher))deck.value=vorher;
    knopf.disabled=!deck.options.length;
  };
  frische();deck.addEventListener('focus',frische);
  knopf.addEventListener('click',async()=>{
    const ziel=deck.value;knopf.disabled=true;stand.textContent='Deckladung wird bestätigt …';
    try {await haken.aufDeck(d,ziel);stand.textContent='Auf Deck '+ziel.toUpperCase()+' geladen — von der Engine bestätigt';}
    catch(e){stand.textContent=e.message;}finally{frische();}
  });
  box.append(deck,knopf);return box;
}

function baueKopie(d) {
  const kasten = document.createElement('div');
  kasten.className = 'export-kopie';
  const satz = document.createElement('span');
  satz.className = 'export-kopie-satz';
  satz.setAttribute('role', 'status');
  const k = neueKopie(d);
  satz.textContent = kopieText(k);
  if (!k) {
    kasten.append(satz);
    return kasten;
  }
  const knopf = document.createElement('button');
  knopf.type = 'button';
  knopf.className = 'knopf knopf-still knopf-schmal';
  knopf.textContent = 'Kopie herunterladen';
  knopf.dataset.kopie = k.name;
  knopf.setAttribute('aria-label', `Eine Kopie von ${k.name} speichern — das Original bleibt im Exportordner`);
  const zeichne = () => {
    satz.textContent = kopieText(k);
    kasten.dataset.phase = k.phase;
    knopf.disabled = k.phase === KopiePhase.LAEDT;
  };
  knopf.addEventListener('click', () => { void kopiere(k, zeichne); });
  zeichne();
  kasten.append(knopf, satz);
  return kasten;
}

/** Überträgt eine Kopie; erst gleiche Bytezahl heißt „Kopie gespeichert“ (`export-ergebnis-stand.js`). */
async function kopiere(k, zeichne) {
  if (!kopieLaedt(k)) return;
  zeichne();
  const adresse = haken?.kopieAdresse?.(k.pfad);
  if (!adresse) { kopieFehler(k, 'keine Verbindung zur Engine'); zeichne(); return; }
  try {
    kopieEnde(k, await uebertrageKopie(k.name, adresse));
  } catch (fehler) {
    if (fehler?.name === 'AbortError') kopieAbgebrochen(k); else kopieFehler(k, String(fehler?.message ?? fehler));
  } finally {
    // Auch nach einem neuen Ergebnis harmlos.
    zeichne();
  }
}

/**
 * Der Pegel, den die Datei selbst trägt: `spitzeFinalDbfs`. Eine ältere Engine schickt
 * nur den Wert vor Ratenwandlung und Format (`spitzeDbfs`) — dann gilt der.
 */
function dateiSpitze(d) {
  return typeof d.spitzeFinalDbfs === 'number' ? d.spitzeFinalDbfs : Number(d.spitzeDbfs);
}

/** Ob die Engine die Datei am Formatpfad begrenzt hat (nur eine Ganzzahl; sie sagt es selbst). */
function istBegrenzt(d) {
  return typeof d.format === 'string' && d.format !== 'float32'
    && Number(d.begrenzteFrames) > 0 && typeof d.spitzeFinalDbfs === 'number';
}

/**
 * Die Spitze vor dem Begrenzen: am Formatübergang, nach der Ratenwandlung
 * (`spitzeVorBegrenzungDbfs`).
 */
function vorBegrenzung(d) {
  return typeof d.spitzeVorBegrenzungDbfs === 'number'
    ? d.spitzeVorBegrenzungDbfs : Number(d.spitzeDbfs);
}

/**
 * Um wie viel dB die Datei über 0 dBFS liegt. 0, wenn nicht. Eine Float32-Datei trägt den
 * Überpegel selbst (ihre eigene Spitze).
 */
function ueberpegel(d) {
  const db = istBegrenzt(d) ? vorBegrenzung(d) : dateiSpitze(d);
  return db > 0 ? db : 0;
}

/**
 * Die Übersteuerungswarnung — aus dem, was in der Datei steht, und mit einem Rat, der
 * wirkt.
 *
 * - Mischung: der Summenregler, um diesen Betrag.
 * - Stems: der Pegel der Spur oder ihrer Clips.
 */
function uebersteuertSatz(dateien) {
  const istStem = (d) => typeof d.spur === 'number';
  const mix = dateien.find((d) => !istStem(d) && ueberpegel(d) > 0);
  const stems = dateien.filter((d) => istStem(d) && ueberpegel(d) > 0);
  const saetze = [];
  if (mix) {
    saetze.push(
      `Übersteuert um ${ueberpegel(mix).toFixed(1)} dB. Normalisiert wird nicht — `
      + `den Summenregler um diesen Betrag senken und noch einmal exportieren.`,
    );
  }
  if (stems.length > 0) {
    const bis = Math.max(...stems.map(ueberpegel));
    const wer = stems.length === 1 ? 'Ein Stem übersteuert' : `${stems.length} Stems übersteuern`;
    saetze.push(
      `${wer} (bis ${bis.toFixed(1)} dB). Der Summenregler wirkt auf Stems nicht — `
      + `den Pegel der Spur oder ihrer Clips senken.`,
    );
  }
  return saetze.join(' ');
}

/**
 * Dezibel als Wort. Das Vorzeichen steht nach dem Runden: Eine Spitze von +0,02 dBTP liest sich als
 * „+0.0" wie ein Fehler, und eine von −0,02 als „−0.0". Beides heisst hier schlicht „0.0".
 */
function dbText(x) {
  const gerundet = Number(Number(x).toFixed(1));
  if (gerundet === 0) return '0.0';
  return `${gerundet > 0 ? '+' : ''}${gerundet.toFixed(1)}`;
}

/**
 * Was in der Datei wirklich steht — ein Satz, wenn es etwas zu sagen gibt.
 *
 * Gesagt wird nur, was zählt. Dazu der True-Peak der Datei, denn er kann über der Spitze
 * liegen.
 */
function ausgabeSatz(dateien) {
  const ton = dateien.filter((d) => typeof d.format === 'string');
  if (ton.length === 0) return '';
  const mix = ton[0];
  const bit = { float32: '32 Bit Float', int24: '24 Bit', int16: '16 Bit' }[mix.format] ?? mix.format;
  const truePeak = `True-Peak ${dbText(mix.truePeakFinalDbtp)} dBTP`;
  if (mix.format === 'float32') {
    return mix.spitzeFinalDbfs > 0
      ? `${bit}: die Spitze (${dbText(mix.spitzeFinalDbfs)} dBFS) bleibt in der Datei erhalten, ${truePeak}.`
      : '';
  }
  const mixBegrenzt = Number(mix.begrenzteFrames) || 0;
  const stemsBegrenzt = ton.slice(1).filter((d) => Number(d.begrenzteFrames) > 0).length;
  if (mixBegrenzt === 0 && stemsBegrenzt === 0) return '';
  const stems = stemsBegrenzt > 0 ? `, dazu ${stemsBegrenzt} Stem-Datei(en)` : '';
  // Der Wert vor dem Begrenzen steht ausdrücklich dabei: Er ist die Zahl, die die Warnung
  // darüber nennt, und die Zeile zeigt ihn links vom Pfeil.
  const davor = mixBegrenzt > 0
    ? ` (vor dem Begrenzen ${dbText(vorBegrenzung(mix))} dBFS)` : '';
  return `${bit}: ${mixBegrenzt} Frames begrenzt${davor}${stems}; danach ${dbText(mix.spitzeFinalDbfs)} dBFS, ${truePeak}.`;
}

/** Ein Fehlschlag: den Knopf zurückgeben, den Grund zeigen. `wort` sagt, was geschah (Vorgabe: abgebrochen). */
export function zeigeFehler(text, wort = 'Abgebrochen') {
  laeuft = false;
  if (el.start) el.start.disabled = false;
  if (el.laufzeile) el.laufzeile.textContent = /Datentraeger voll|Datenträger voll/.test(String(text)) ? 'Datenträger voll — nicht exportiert' : wort;
  if (el.lauf) el.lauf.dataset.bestaetigt = 'false';
  if (el.warnung) el.warnung.textContent = String(text ?? '');  // Die ganze Absage muss lesbar sein: auch ihre letzte Zeile, nicht nur der Anfang.
  zeigeImBild(el.warnung);
}

// ── Abbruch und fremde Aufträge

/**
 * Der Satz zu jeder Phase des eigenen Exports ab dem Abbruchwunsch — jede Phase hat ihren eigenen, damit niemand raten muss, wo
 * der Abbruch gerade steht. Die Phasen davor zeigt der Balken (`zeigeFortschritt`).
 */
const ABBRUCH_SATZ = {
  [Phase.ABBRUCH_GESENDET]: 'Abbruch wird gesendet …',
  [Phase.ABBRUCH_ANGENOMMEN]: 'Abbruch angenommen — die Engine hört am nächsten Prüfpunkt auf, Teil-Dateien werden entfernt …',
  [Phase.ABGEBROCHEN]: 'Abgebrochen — es bleibt keine Datei liegen',
  [Phase.ZU_SPAET]: 'Zu spät abgebrochen — der Export war schon fertig, die Datei liegt',
};

/** Wie die Karte einen fremden Export nennt: Art, Herkunft, Stand. */
function fremdText(f) {
  const was = f.art === 'muster' ? 'Beat aus dem Sequenzer' : 'Schnittexport';
  // Die Musterrechnung meldet keinen Fortschritt: Eine Zahl wäre eine Behauptung ohne Messung.
  const stand = f.abbruch
    ? 'Abbruch angenommen — läuft aus'
    : (f.art === 'muster' ? 'läuft' : `${Math.round(f.anteil * 100)} %`);
  return `${was} aus einem anderen oder früheren Fenster · ${stand}`;
}

/**
 * Zeichnet den Stand der Aufträge (`schnitt-export-stand.js`) in die Karte: den Abbruchknopf, den Satz zur Phase, den Block der
 * fremden Aufträge mit ihren Knöpfen. Idempotent — wird bei jedem Ereignis und jedem Statusbericht gerufen, und fasst Zeilen,
 * deren Auftrag derselbe bleibt, nicht an (ein Knopf, der mitten im Klick ersetzt wird, verliert den Klick).
 *
 * @param {object} s der Stand aus `neuerStand()` (`schnitt-export-stand.js`)
 */
export function zeigeExportStand(s) {
  const eigen = s.eigen;
  const phase = eigen ? eigen.phase : 'bereit';
  if (el.lauf) el.lauf.dataset.phase = phase;

  // Der eigene Auftrag. „Abbrechen“ steht im Fuss neben „Exportieren“ und gilt nur für den Auftrag, der läuft — erst ab dem
  // Augenblick, in dem die Engine seine Nummer genannt hat (`exportGestartet`); davor gibt es nichts, was sie abbrechen könnte.
  const imLauf = eigen !== null && !istEnde(eigen.phase);
  if (el.abbrechen) {
    el.abbrechen.hidden = !imLauf;
    const kannAbbrechen = eigen !== null && eigen.phase === Phase.LAEUFT;
    el.abbrechen.disabled = !kannAbbrechen;
    el.abbrechen.textContent = eigen !== null && eigen.phase === Phase.GESENDET
      ? 'Abbrechen (gleich möglich)'
      : (kannAbbrechen ? 'Abbrechen' : 'Abbruch läuft …');
    el.abbrechen.setAttribute('aria-label', kannAbbrechen
      ? 'Den laufenden Export abbrechen — es bleibt keine Datei liegen'
      : (eigen !== null && eigen.phase === Phase.GESENDET
        ? 'Abbrechen geht, sobald die Engine den Export angenommen hat'
        : 'Der Abbruch läuft'));
  }
  if (eigen !== null && ABBRUCH_SATZ[eigen.phase]) {
    if (el.lauf) el.lauf.hidden = false;
    if (el.laufzeile) el.laufzeile.textContent = ABBRUCH_SATZ[eigen.phase];
  }
  if (eigen !== null && eigen.phase === Phase.ABGEBROCHEN) {
    laeuft = false;
    if (el.start) el.start.disabled = false;
    if (el.warnung) el.warnung.textContent = '';
    if (el.liste) el.liste.textContent = '';
    if (el.kopf) el.kopf.textContent = '';
  }
  // „beendet“ oder „unbekannt“ auf einen Abbruch.
  if (eigen !== null && eigen.hinweis && eigen.phase === Phase.LAEUFT && el.warnung) el.warnung.textContent = eigen.hinweis;

  // Fremde Aufträge. Die Zeilen werden angelegt und entfernt, wenn sich der Auftrag ändert — nicht bei jedem Prozent.
  if (!el.fremde || !el.fremdeListe) return;
  el.fremde.hidden = s.fremde.length === 0;
  const vorhanden = new Map([...el.fremdeListe.children].map((li) => [li.dataset.exportId, li]));
  for (const f of s.fremde) {
    let li = vorhanden.get(String(f.exportId));
    if (!li) {
      li = document.createElement('li');
      li.className = 'export-fremd';
      li.dataset.exportId = String(f.exportId);
      const text = document.createElement('span');
      text.className = 'export-fremd-text';
      const knopf = document.createElement('button');
      knopf.type = 'button';
      knopf.className = 'knopf knopf-still knopf-schmal';
      knopf.dataset.fremdAbbrechen = String(f.exportId);
      li.append(text, knopf);
      el.fremdeListe.append(li);
    }
    vorhanden.delete(String(f.exportId));
    const text = li.querySelector('.export-fremd-text');
    const knopf = li.querySelector('button');
    const satz = fremdText(f);
    if (text && text.textContent !== satz) text.textContent = satz;
    li.dataset.abbruch = String(f.abbruch);
    if (knopf) {
      const aus = f.abbruch || f.abbruchGesendet;
      if (knopf.disabled !== aus) knopf.disabled = aus;
      const beschriftung = aus ? 'Abbruch läuft …' : 'Abbrechen';
      if (knopf.textContent !== beschriftung) knopf.textContent = beschriftung;
      knopf.setAttribute('aria-label', aus
        ? 'Der Abbruch dieses Exports läuft'
        : 'Diesen Export abbrechen — er läuft in einem anderen oder früheren Fenster');
    }
  }
  for (const li of vorhanden.values()) li.remove();
}

// ── Das Ausgabeformat

/**
 * Baut die Formatzeile und hängt sie unter die Formatwahl.
 *
 * Sie entsteht in JavaScript und nicht in `schnitt.html`. Die Karte gehört dem
 * Schnitt; eine zweite Datei anzufassen, um fünf Felder hinzuzufügen, hiesse,
 * dieselbe Zeile an zwei Orten zu pflegen.
 */
function baueFormatzeile() {
  const anker = el.format?.closest('.export-zeile') ?? el.format?.parentElement;
  if (!anker || document.getElementById('schnitt-export-rate')) return;

  // Zugeklappt: Fünf offene Felder schöben, was darunter liegt, hinter die Kante.
  const klappe = document.createElement('details');
  klappe.className = 'export-format-klappe';
  const griff = document.createElement('summary');
  griff.textContent = 'Abtastrate, Bitformat, Dither, Fahne, Dateiname';
  klappe.append(griff);

  const zeile = document.createElement('div');
  zeile.className = 'export-unterzeile export-format-zeile';
  klappe.append(zeile);

  const waehler = (id, beschriftung, werte, vorgabe) => {
    const label = document.createElement('label');
    label.className = 'export-format-feld';
    label.htmlFor = id;
    label.append(beschriftung);
    const wahl = document.createElement('select');
    wahl.id = id;
    for (const [wert, text] of werte) {
      const o = document.createElement('option');
      o.value = wert;
      o.textContent = text;
      wahl.append(o);
    }
    wahl.value = vorgabe;
    label.append(wahl);
    zeile.append(label);
    return wahl;
  };

  el.rate = waehler('schnitt-export-rate', 'Abtastrate ', [
    ['0', 'wie die Fläche'],
    ['44100', '44,1 kHz'],
    ['48000', '48 kHz'],
    ['96000', '96 kHz'],
  ], '0');
  el.bits = waehler('schnitt-export-bits', 'Bitformat ', [
    ['float32', '32 Bit Float'],
    ['int24', '24 Bit'],
    ['int16', '16 Bit'],
  ], 'float32');

  const haken2 = (id, beschriftung, an, titel) => {
    const label = document.createElement('label');
    label.className = 'export-format-haken';
    const kasten = document.createElement('input');
    kasten.type = 'checkbox';
    kasten.id = id;
    kasten.checked = an;
    label.append(kasten, beschriftung);
    // Der Satz steht als versteckter Text am Haken, damit ein Vorleser ihn bekommt.
    if (titel) {
      const hinweis = document.createElement('small');
      hinweis.className = 'visuell-versteckt';
      hinweis.id = `${id}-hinweis`;
      hinweis.textContent = titel;
      label.append(hinweis);
      kasten.setAttribute('aria-describedby', hinweis.id);
    }
    zeile.append(label);
    return kasten;
  };

  el.dither = haken2(
    'schnitt-export-dither',
    ' Dither',
    true,
    'TPDF — wirkt nur, wenn das Bitformat wirklich reduziert. Bei 32 Bit Float geschieht nichts.',
  );
  el.fahne = haken2(
    'schnitt-export-fahne',
    ' Fahne',
    false,
    'Hinter einem Bereich mitschreiben, was noch über −60 dBFS steht — höchstens 10 s.',
  );

  el.wavInfo = haken2('schnitt-export-info', ' WAV-Informationen', false,
    'Projektname und DJ HADES als INFO-Chunk der WAV-Datei. Audio bleibt unverändert; FLAC bekommt keinen WAV-Chunk.');
  el.ordnerJeExport = haken2('schnitt-export-ordner', ' Eigener Exportordner', false,
    'Mix, Stems und Cue-Sheet gemeinsam im Unterordner mit dem Namen des Mixes. Vorhandene Dateien bleiben geschützt.');
  el.familie = haken2('schnitt-export-familie', ' Familienmanifest', false,
    'Neben dem WAV-Mix eine Datei <name>.wav.familie.json: Endprüfung und musikalische Fassung, damit eine extern erzeugte Hör-MP3 oder Upload-Kopie ausdrücklich zugeordnet werden kann. FLAC bekommt keines.');

  const vorlage = document.createElement('label');
  vorlage.className = 'export-format-feld';
  vorlage.htmlFor = 'schnitt-export-vorlage';
  vorlage.append('Dateiname ');
  const feld = document.createElement('input');
  feld.type = 'text';
  feld.id = 'schnitt-export-vorlage';
  feld.placeholder = '{projekt}{spur}{bereich}';
  feld.size = 24;
  // Kein `title`: Der Platzhalter zeigt die Vorlage, der Satz dazu steht versteckt
  // am Feld.
  const vorlageHinweis = document.createElement('small');
  vorlageHinweis.className = 'visuell-versteckt';
  vorlageHinweis.id = 'schnitt-export-vorlage-hinweis';
  vorlageHinweis.textContent = 'Vorlage mit {projekt}, {spur} und {bereich}. Leer heisst {projekt}{spur}{bereich}.';
  feld.setAttribute('aria-describedby', vorlageHinweis.id);
  vorlage.append(feld, vorlageHinweis);
  zeile.append(vorlage);
  el.vorlage = feld;

  // Dither ohne Reduktion tut nichts — und das steht am Haken, statt
  // still zu geschehen.
  let wavBits = el.bits?.value || 'float32';
  const frischeDither = () => {
    const flac = el.format?.value === 'flac';
    if (el.wavInfo) el.wavInfo.disabled = flac;
    if (el.familie) el.familie.disabled = flac;
    if (el.bits) {
      // FLAC schreibt immer 24 Bit; die WAV-Wahl bleibt fuer den Rueckweg erhalten.
      if (!el.bits.disabled) wavBits = el.bits.value;
      el.bits.value = flac ? 'int24' : wavBits;
      el.bits.disabled = flac;
    }
    const reduziert = flac || el.bits?.value !== 'float32';
    if (el.dither) el.dither.disabled = !reduziert;
  };
  el.bits?.addEventListener('change', frischeDither);
  el.format?.addEventListener('change', frischeDither);
  frischeDither();

  anker.after(klappe);
}

let vorhoerBild=null,masterBusy=false,vorhoerFehler='';
export function zeigeVorhoerStand(b) {
  vorhoerBild=b;
  if(el.vorhoerStand){
    const lauf=Number.isFinite(b.position)&&b.abtastrate>0?' · '+(b.position/b.abtastrate).toFixed(1)+' / '+(b.frames/b.abtastrate).toFixed(1)+' s':'';
    const stand=dateivorschauStandText(b);
    el.vorhoerStand.textContent=vorhoerFehler||b.text+(stand?' · '+stand:'')+lauf;
  }
  if(el.vorhoeren)el.vorhoeren.disabled=b.beschäftigt===true||b.stopOffen===true;
  if(el.vorhoerStop)el.vorhoerStop.disabled=b.stopOffen===true;
}
function frischeMasterStand() {
  if(el.masterBox)el.masterBox.hidden=el.zielMaster?.checked!==true;
  const a=haken?.modell?.().renderMaster;
  if(el.masterStand)el.masterStand.textContent=masterAuftragText(a);
  if(!masterBusy&&a?.quelle?.art&&el.masterQuelle&&!el.masterQuelle.dataset.beruehrt){
    el.masterQuelle.value=a.quelle.art;
    if(el.masterName&&!el.masterName.dataset.beruehrt)el.masterName.value=a.name||'';
  }
}
function baueMasterVorhoeren() {
  const gruppe=el.zielMaster?.closest('fieldset');
  if(!gruppe||document.getElementById('schnitt-export-masterstand'))return;
  const knoten=(tag,id,text)=>{const n=document.createElement(tag);if(id)n.id=id;if(text)n.textContent=text;return n;};
  const box=knoten('div','schnitt-export-masterstand');box.className='export-masterstand';box.hidden=true;
  const qlabel=knoten('label',null,'Masterquelle '),quelle=knoten('select','schnitt-export-masterquelle');
  quelle.append(new Option('Projektmaster','projektmaster'),new Option('Aktuelles Pult','aktuellesPult'));qlabel.append(quelle);
  const nlabel=knoten('label',null,'Name des festen Stands '),name=knoten('input','schnitt-export-mastername');name.type='text';name.maxLength=100;name.value='Mein Master';nlabel.append(name);
  const uebernehmen=knoten('button','schnitt-export-master-uebernehmen','Masterstand übernehmen');uebernehmen.type='button';uebernehmen.className='knopf knopf-still knopf-schmal';
  const stand=knoten('p','schnitt-export-master-stand');stand.className='karte-hinweis';stand.setAttribute('role','status');
  const hinweis=knoten('p',null,'Der übernommene Stand bleibt fest. Für geänderte Masterregler erneut übernehmen.');hinweis.className='karte-hinweis';
  box.append(qlabel,nlabel,uebernehmen,stand,hinweis);gruppe.append(box);
  el.masterBox=box;el.masterQuelle=quelle;el.masterName=name;el.masterStand=stand;
  quelle.addEventListener('change',()=>{quelle.dataset.beruehrt='true';});
  name.addEventListener('input',()=>{name.dataset.beruehrt='true';});
  uebernehmen.addEventListener('click',async()=>{
    if(masterBusy)return;
    masterBusy=true;uebernehmen.disabled=true;quelle.disabled=true;name.disabled=true;stand.textContent='Projekt und Masterstand werden vorbereitet …';
    try{await haken.masterUebernehmen(quelle.value,name.value);frischeMasterStand();}
    catch(e){stand.textContent=e.message;}
    finally{masterBusy=false;uebernehmen.disabled=false;quelle.disabled=false;name.disabled=false;}
  });
  const vor=knoteVorhoer();
  gruppe.after(vor);
  function knoteVorhoer(){
    const feld=knoten('fieldset');feld.className='export-gruppe';feld.append(knoten('legend',null,'Vorhören'));
    const zeile=knoten('div');zeile.className='export-vorhoer-aktionen';
    const spielen=knoten('button','schnitt-export-vorhoeren','Gewählten Bereich vorhören');spielen.type='button';spielen.className='knopf knopf-still knopf-schmal';
    const stop=knoten('button','schnitt-export-vorhoer-stopp','Vorhören beenden');stop.type='button';stop.className='knopf knopf-still knopf-schmal';
    const status=knoten('p','schnitt-export-vorhoer-stand','Bereit zum Vorhören.');status.className='karte-hinweis';status.setAttribute('role','status');
    const info=knoten('p',null,'Vorhören bindet den gewählten Bereich und Klangstand. Nach Änderungen erneut vorhören. Für lange Flächen einen kürzeren Bereich wählen.');info.className='karte-hinweis';
    zeile.append(spielen,stop);feld.append(zeile,status,info);el.vorhoeren=spielen;el.vorhoerStop=stop;el.vorhoerStand=status;
    spielen.addEventListener('click',()=>{
      vorhoerFehler='';
      const bereich=bereichAusKarte();
      if(gewaehlteArt()!=='ganz'&&(!bereich||bereich.bisTakt<=bereich.vonTakt)){vorhoerFehler='Einen gültigen Bereich wählen.';status.textContent=vorhoerFehler;return;}
      const r=haken.vorhoeren({bereich,ziel:el.zielMaster?.checked===true?'mastermix':'schnittmix',fahne:el.fahne?.checked===true});
      if(r?.grund){vorhoerFehler=r.grund;status.textContent=r.grund;}
    });
    stop.addEventListener('click',()=>{vorhoerFehler='';const r=haken.vorhoerStopp();if(r?.grund){vorhoerFehler=r.grund;status.textContent=r.grund;}});
    return feld;
  }
  if(vorhoerBild)zeigeVorhoerStand(vorhoerBild);
}

// ── Rüsten ───────────────────────────────────────────────────────────────

/**
 * Hängt die Karte an die Seite.
 *
 * @param {{modell: () => {marken: Array<{takt:number,name:string}>, regionen: Array<{vonTakt:number,bisTakt:number,name:string}>,
 *   clips: Array<{startTakt:number,laengeTakte:number}>}, auswahlBereich: () => ({vonTakt:number, bisTakt:number}|null),
 *   flaecheEnde: () => number, exportieren: (umfang: object) => ({id: number}|{grund: string}|void), abbrechen?: () => void,
 *   fremdAbbrechen?: (exportId: number) => void, zeigeStand?: () => void}} h `exportieren` sagt mit `{ grund }`, dass nichts
 *   gesendet wurde. `abbrechen` bricht den eigenen Export ab, `fremdAbbrechen` einen fremden; `zeigeStand` lässt die Karte beim
 *   Öffnen den Stand der Aufträge neu zeichnen.
 */
export function ruesteExport(h) {
  haken = h;
  el.schirm = document.getElementById('schnitt-export-schirm');
  el.schliessen = document.getElementById('schnitt-export-schliessen');
  el.start = document.getElementById('schnitt-export-start');
  el.auswahlRadio = document.getElementById('schnitt-export-auswahl');
  el.auswahlText = document.getElementById('schnitt-export-auswahl-text');
  el.markenRadio = document.getElementById('schnitt-export-marken-radio');
  el.markeVon = document.getElementById('schnitt-export-marke-von');
  el.markeBis = document.getElementById('schnitt-export-marke-bis');
  el.regionRadio = document.getElementById('schnitt-export-region-radio');
  el.regionWahl = document.getElementById('schnitt-export-region');
  el.regionText = document.getElementById('schnitt-export-region-text');
  el.takteRadio = document.getElementById('schnitt-export-takte-radio');
  el.von = document.getElementById('schnitt-export-von');
  el.bis = document.getElementById('schnitt-export-bis');
  el.stems = document.getElementById('schnitt-export-stems');
  el.cue = document.getElementById('schnitt-export-cue');
  el.cueText = document.getElementById('schnitt-export-cue-text');
  el.format = document.getElementById('schnitt-export-format');
  el.zielMaster = document.getElementById('schnitt-export-ziel-mastermix');
  el.zielStems = document.getElementById('schnitt-export-ziel-stems');
  el.abbrechen = document.getElementById('schnitt-export-abbrechen');
  el.fremde = document.getElementById('schnitt-export-fremde');
  el.fremdeListe = document.getElementById('schnitt-export-fremde-liste');
  el.lauf = document.getElementById('schnitt-export-lauf');
  el.balken = document.getElementById('schnitt-export-balken');
  el.fuellung = document.getElementById('schnitt-export-fuellung');
  el.laufzeile = document.getElementById('schnitt-export-laufzeile');
  el.liste = document.getElementById('schnitt-export-liste');
  el.warnung = document.getElementById('schnitt-export-warnung');
  // Der Kopfsatz des Ergebnisses: was die Engine gerendert hat.
  if (el.liste && !document.getElementById('schnitt-export-ergebnis-kopf')) {
    el.kopf = document.createElement('p');
    el.kopf.id = 'schnitt-export-ergebnis-kopf';
    el.kopf.className = 'karte-hinweis export-ergebnis-kopf';
    el.kopf.setAttribute('role', 'status');
    el.liste.before(el.kopf);
  } else {
    el.kopf = document.getElementById('schnitt-export-ergebnis-kopf');
  }
  // Die beiden Unterzeilen über ihre Felder finden — sie haben keine
  // eigene Kennung, und eine zu vergeben hiesse, sie zweimal zu benennen.
  baueFormatzeile();
  baueVorab();
  baueMasterVorhoeren();
  baueStemWahl();
  const bereichAnker = el.von?.closest('fieldset');
  if (bereichAnker && haken?.modell) {
    el.bereichBild = ruesteExportBereich(bereichAnker, {
      modell: () => haken.modell(), ende: () => haken.flaecheEnde(), bereich: bereichAusKarte, welle: clip => haken.exportWelle?.(clip),
      setze: b => { el.von.value = String(b.vonTakt + 1); el.bis.value = String(b.bisTakt + 1); el.bis.dataset.beruehrt='true'; setzeArt('takte'); zeigeRuhende(); },
    });
  }
  el.markenZeile = el.markeVon?.closest('.export-unterzeile') ?? null;
  el.regionZeile = el.regionWahl?.closest('.export-unterzeile') ?? null;
  el.takteZeile = el.von?.closest('.export-unterzeile') ?? null;

  el.schirm?.addEventListener('input', zeigeVorab);
  el.schirm?.addEventListener('change', zeigeVorab);
  el.schliessen?.addEventListener('click', () => schalteKarte(false));
  el.start?.addEventListener('click', starte);
  // Abbrechen ist eine ausdrückliche Handlung: Schliessen der Karte, Neuladen und Verbindungsabriss brechen nichts ab.
  el.abbrechen?.addEventListener('click', () => haken?.abbrechen?.());
  el.fremdeListe?.addEventListener('click', (e) => {
    const knopf = e.target instanceof Element ? e.target.closest('[data-fremd-abbrechen]') : null;
    if (knopf instanceof HTMLButtonElement && !knopf.disabled) haken?.fremdAbbrechen?.(Number(knopf.dataset.fremdAbbrechen));
  });
  for (const k of document.querySelectorAll('input[name="schnitt-export-bereich"]')) {
    k.addEventListener('change', zeigeRuhende);
  }
  // Der Satz zu Mastermix und Stems folgt beiden Wahlen (siehe `zeigeZielHinweis`).
  for (const k of document.querySelectorAll('input[name="schnitt-export-ziel"]')) {
    k.addEventListener('change', zeigeZielHinweis);
  }
  el.stems?.addEventListener('change', zeigeZielHinweis);
  el.bis?.addEventListener('input', () => {
    if (el.bis) el.bis.dataset.beruehrt = 'true';
  });
  // Wer in ein Feld schreibt, meint auch die Zeile darüber.
  for (const feld of [el.von, el.bis]) {
    feld?.addEventListener('focus', () => {
      setzeArt('takte');
      zeigeRuhende();
    });
  }
  for (const feld of [el.markeVon, el.markeBis]) {
    feld?.addEventListener('focus', () => {
      if (el.markenRadio?.disabled) return;
      setzeArt('marken');
      zeigeRuhende();
    });
  }
  el.regionWahl?.addEventListener('focus', () => {
    if (el.regionRadio?.disabled) return;
    setzeArt('region');
    zeigeRuhende();
  });

  // Esc schliesst — in der Capture-Phase, damit der Tastenblock in `schnitt.js`
  // die Taste gar nicht erst sieht. Sonst startete die Leertaste über der offenen
  // Karte die Wiedergabe.
  document.addEventListener('keydown', (e) => {
    if (!karteOffen()) return;
    if (e.key === 'Escape') {
      if (el.bereichBild?.zieht?.()) return;
      e.preventDefault();
      schalteKarte(false);
      return;
    }
    const ziel = e.target;
    if (ziel instanceof HTMLInputElement
      || ziel instanceof HTMLButtonElement
      || ziel instanceof HTMLSelectElement) return;
    if (e.key === ' ' || e.code === 'Space' || e.key === '?') e.preventDefault();
  }, true);
}
