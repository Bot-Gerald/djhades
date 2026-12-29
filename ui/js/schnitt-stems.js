/**
 * Stems: eine Quelle in zwei Spuren zerlegen.
 *
 * ## Was hier steht
 *
 * Die Klappe „Stems" im Werkzeugband: die Liste der Anbieter mit ihrer
 * Grösse, der Schalter, der das Werkzeug überhaupt erst einschaltet, ein
 * Knopf zum Trennen, einer zum Abbrechen und die Zahlen danach.
 *
 * Die Klappe ist zu, der Schalter aus, und ohne Schalter antwortet die Route mit
 * einem Satz statt mit einer Rechnung.
 */

import { token } from './websocket.js';
import { analyseMaterialAbfrage } from './analyse-material.js';
import { vierInstrumente } from './schnitt-stem-spuren.js';

const el = {};
let haken = null;
/** Was die Engine zuletzt über die Anbieter gesagt hat. */
let stand = null;
/** Was die Engine zuletzt über UMX-HQ gesagt hat (`/stems-instrumente-status`). */
let umx = null;
/**
 * Die Nummer des laufenden Auftrags, oder 0 vor dem ersten.
 *
 * Sie beginnt bei der Uhr und nicht bei eins. Die Nummer ist im Broker eine
 * *Generation* im Bereich `stems-trennung`.
 */
let auftrag = Math.floor(Date.now() / 1000);
let zaehler = 0;
let laeuft = false;

/**
 * Hängt die Klappe ein.
 *
 * @param {{zustand: () => object,
 *          uebernehmen: (id:string, ergebnis:object) => string,
 *          uebernehmenInstrumente: (id:string, ergebnis:object) => string,
 *          hinweis: (text:string) => void}} anschluss
 */
export function ruesteStems(anschluss) {
  haken = anschluss;
  el.klappe = document.getElementById('schnitt-stems');
  el.an = document.getElementById('schnitt-stems-an');
  el.anbieter = document.getElementById('schnitt-stems-anbieter');
  el.groesse = document.getElementById('schnitt-stems-groesse');
  el.trennen = document.getElementById('schnitt-stems-trennen');
  el.abbruch = document.getElementById('schnitt-stems-abbruch');
  el.modelle = document.getElementById('schnitt-stems-modelle');
  el.modellWeg = document.getElementById('schnitt-stems-modell-weg');
  el.stand = document.getElementById('schnitt-stems-stand');
  el.umxStand = document.getElementById('schnitt-stems-umx-stand');
  el.umxBereich = document.getElementById('schnitt-stems-umx-bereich');
  el.instrumente = document.getElementById('schnitt-stems-instrumente');
  if (!el.an) return;

  el.an.addEventListener('change', schalten);
  el.anbieter?.addEventListener('change', felder);
  el.trennen?.addEventListener('click', trennen);
  el.instrumente?.addEventListener('click', trennenInstrumente);
  el.abbruch?.addEventListener('click', abbrechen);
  el.modellWeg?.addEventListener('click', modellEntfernen);
  // Erst beim Aufklappen fragen. Die Klappe ist zu, solange niemand
  // sie öffnet; eine Anfrage beim Laden der Seite wäre Arbeit für ein
  // Werkzeug, das keiner benutzt.
  el.klappe?.addEventListener('toggle', () => {
    if (el.klappe.open) hole();
  });
  felder();
}

/**
 * Ob unten gerade ein Ergebnis steht, das die Lagebeschreibung nicht
 * überschreiben darf.
 *
 * Warum es diesen Schalter braucht: `stemsAuffrischen()` hängt in der
 * Zeichenschleife der Schnittseite und ruft `felder()` viele Male je Sekunde.
 */
let gehalten = false;
/** Der Clip, für den das gehaltene Ergebnis gilt. */
let gehaltenFuer = null;

/**
 * Schreibt die Zeile unten in der Klappe.
 *
 * @param {boolean} halten `true` für ein Ergebnis, das stehen bleibt, bis
 *   der Anwender etwas anderes tut.
 */
function sage(text, halten = false) {
  if (el.stand) el.stand.textContent = text;
  gehalten = halten;
  gehaltenFuer = halten ? clip()?.id || null : null;
}

/** Zwei Stellen, deutsches Komma — wie überall auf dieser Seite. */
function zahl(x, stellen = 1) {
  return Number(x).toFixed(stellen).replace('.', ',');
}

export function bytes(n) {
  const b = Number(n) || 0;
  if (b <= 0) return '0 B';
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${zahl(b / 1024)} KiB`;
  return `${zahl(b / (1024 * 1024))} MiB`;
}

/** Ein Dezibelwert, oder „−∞ dB" für Stille. */
export function db(x) {
  if (x === null || x === undefined || !Number.isFinite(Number(x))) return '−∞ dB';
  return `${zahl(Number(x))} dB`.replace('-', '−');
}

/** Der gewählte Clip aus dem Modell — oder `null`. */
function clip() {
  const z = haken?.zustand ? haken.zustand() : null;
  return z?.clip || null;
}

/** Die Kennung des gewählten Anbieters. */
function kennung() {
  return el.anbieter?.value || 'hpss';
}

/** Der Eintrag zu dieser Kennung aus der letzten Antwort. */
function anbieterEintrag() {
  return (stand?.anbieter || []).find((a) => a.kennung === kennung()) || null;
}

// ── Die Engine fragen ───────────────────────────────────────────────────

async function hole() {
  try {
    const antwort = await fetch(`/stems-anbieter?token=${encodeURIComponent(token())}`);
    if (!antwort.ok) {
      sage(`Keine Auskunft: ${antwort.status} ${await antwort.text()}`, true);
      return;
    }
    stand = await antwort.json();
    // UMX-HQ fragt eine eigene Route: Vier Instrumente sind kein Anbieter der
    // Zwei-Anteil-Liste. Ohne Antwort bleibt der Knopf gesperrt.
    try {
      const u = await fetch(`/stems-instrumente-status?token=${encodeURIComponent(token())}`);
      umx = u.ok ? await u.json() : { installiert: false, grund: `Keine Auskunft: ${u.status}` };
    } catch (fehler) {
      umx = { installiert: false, grund: `Keine Auskunft: ${fehler}` };
    }
    zeigeAnbieter();
    felder();
  } catch (fehler) {
    sage(`Keine Auskunft: ${fehler}`, true);
  }
}

// ── Vier Instrumente

/** Die Modellzeile: bereit mit Budget, oder der Satz der Engine. */
export function umxStandText(u) {
  if (!u) return '—';
  if (!u.installiert) return u.grund || 'UMX-HQ ist nicht installiert';
  const budget = Number(u.arbeitBudgetBytes) > 0 ? ` · höchstens ${bytes(u.arbeitBudgetBytes)}` : '';
  return `UMX-HQ bereit · ein Kern${budget}`;
}

/**
 * Ob der gewählte Clip in einen Lauf passt. Die Grenze ist die der Engine
 * (`fensterSekundenMax`); ein längerer Clip würde nur zum Teil gerechnet und
 * dann nicht übernommen — also gar nicht erst starten.
 */
export function umxBereich(c, u) {
  const max = Number(u?.fensterSekundenMax) || 0;
  const spanne = Number(c?.quelleSpanneS);
  if (!c || !(spanne > 0)) return { passt: false, text: 'Erst einen Clip wählen' };
  const sekunden = `${zahl(spanne)} s`;
  if (max > 0 && spanne > max + 1e-6) {
    return { passt: false, text: `${sekunden} — länger als ${zahl(max, 0)} s je Lauf; den Clip teilen oder kürzen` };
  }
  return { passt: true, text: max > 0 ? `${sekunden} des Clips (höchstens ${zahl(max, 0)} s je Lauf)` : sekunden };
}

/** Der Ergebnissatz: Bereich, Methode, Rest, Dauer, gerechneter Speicher. */
export function instrumenteMeldung(d) {
  const m = d?.material;
  const bereich = m ? ` (${zahl(m.vonS)}–${zahl(m.bisS)} s der Quelle)` : '';
  const speicher = Number(d?.arbeitBytes) > 0
    ? ` · gerechnet ${bytes(d.arbeitBytes)} von ${bytes(d.arbeitBudgetBytes)}` : '';
  return `Vier Spuren${bereich} · Gesang, Schlagzeug, Bass, Rest · ${d?.profil || 'UMX-HQ'}`
    + ` · Rest ${db(d?.differenzDb)} · ${d?.dauerMs} ms${speicher}`;
}

/**
 * Übernommene Dateien gehören dem Projekt und bleiben.
 */
async function verwerfe(d) {
  let weg = 0;
  for (const stem of d?.stems || []) {
    try {
      const antwort = await fetch(`/stems-instrumente-verwerfen?pfad=${encodeURIComponent(stem.pfad)}`
        + `&token=${encodeURIComponent(token())}`, { method: 'POST' });
      if (antwort.ok) weg += 1;
    } catch {
      // Ein Fehler hier lässt die Datei liegen; der Satz sagt, wie viele weg sind.
    }
  }
  return weg;
}

async function trennenInstrumente() {
  const c = clip();
  if (!c || laeuft) return;
  auftrag += 1;
  const nummer = auftrag;
  laeuft = true;
  felder();
  const begonnen = performance.now();
  zaehler = window.setInterval(() => {
    sage(`UMX-HQ rechnet … ${zahl((performance.now() - begonnen) / 1000)} s — „Abbrechen" hört auf.`);
  }, 200);
  let meldung = '';
  let ergebnis = null;
  let uebernommen = false;
  try {
    const antwort = await fetch(`/stems-instrumente?pfad=${encodeURIComponent(c.pfad)}`
      + analyseMaterialAbfrage(c)
      + `&anbieter=umxhq&auftrag=${nummer}&token=${encodeURIComponent(token())}`, { method: 'POST' });
    if (!antwort.ok) {
      meldung = `Nicht getrennt: ${antwort.status} ${await antwort.text()}`;
      return;
    }
    const d = await antwort.json();
    ergebnis = d;
    if (!vierInstrumente(d)) {
      meldung = 'Nicht getrennt: die Engine nennt nicht die vier Instrumente.';
      return;
    }
    const klage = haken?.uebernehmenInstrumente
      ? haken.uebernehmenInstrumente(c.id, d) : 'Die Projektübernahme ist nicht bereit';
    if (klage) {
      meldung = `Getrennt, aber nicht übernommen: ${klage}`;
      return;
    }
    uebernommen = true;
    meldung = instrumenteMeldung(d);
    haken?.hinweis?.('Instrumente: vier neue Spuren — Strg+Z nimmt sie zurück');
  } catch (fehler) {
    meldung = `Nicht getrennt: ${fehler}`;
  } finally {
    window.clearInterval(zaehler);
    if (ergebnis && !uebernommen) {
      const weg = await verwerfe(ergebnis);
      meldung += ` — ${weg} von ${ergebnis.stems?.length || 0} Dateien wieder entfernt.`;
    }
    laeuft = false;
    felder();
    if (meldung) sage(meldung, true);
  }
}

/** Baut die Anbieterliste und die Liste der Modelldateien neu. */
function zeigeAnbieter() {
  if (!stand) return;
  if (el.an) el.an.checked = stand.aktiv === true;
  if (el.anbieter) {
    const vorher = el.anbieter.value;
    el.anbieter.replaceChildren();
    for (const a of stand.anbieter || []) {
      const zeile = document.createElement('option');
      zeile.value = a.kennung;
      zeile.textContent = a.verfuegbar ? a.name : `${a.name} — nicht verfügbar`;
      el.anbieter.appendChild(zeile);
    }
    if (vorher && (stand.anbieter || []).some((a) => a.kennung === vorher)) {
      el.anbieter.value = vorher;
    }
  }
  if (el.modelle) {
    el.modelle.replaceChildren();
    for (const datei of stand.modelldateien || []) {
      const zeile = document.createElement('option');
      zeile.value = datei.name;
      zeile.textContent = `${datei.name} (${bytes(datei.bytes)})`;
      el.modelle.appendChild(zeile);
    }
    if (!(stand.modelldateien || []).length) {
      const leer = document.createElement('option');
      leer.value = '';
      leer.textContent = 'keine Modelldatei';
      el.modelle.appendChild(leer);
    }
  }
}

/** Setzt die Felder auf den Zustand — oder sperrt sie. */
function felder() {
  const an = Boolean(el.an?.checked);
  const eintrag = anbieterEintrag();
  const hat = Boolean(clip());
  if (el.groesse) {
    el.groesse.textContent = eintrag ? bytes(eintrag.groesseBytes) : '—';
  }
  if (el.anbieter) el.anbieter.disabled = !an;
  if (el.trennen) {
    el.trennen.disabled = !an || !hat || laeuft || !(eintrag ? eintrag.verfuegbar : true);
  }
  if (el.abbruch) el.abbruch.disabled = !laeuft;
  if (el.modelle) el.modelle.disabled = !an || !(stand?.modelldateien || []).length;
  if (el.modellWeg) el.modellWeg.disabled = !an || !(stand?.modelldateien || []).length;
  const bereich = umxBereich(clip(), umx);
  if (el.umxStand) el.umxStand.textContent = umxStandText(umx);
  if (el.umxBereich) el.umxBereich.textContent = bereich.text;
  if (el.instrumente) {
    // Kein Start bei fehlendem Modell, zu langem Clip oder voller Fläche.
    const frei = Number(haken?.zustand?.()?.spurenFrei ?? 4);
    el.instrumente.disabled = !an || laeuft || !umx?.installiert || !bereich.passt || frei < 4;
  }
  if (laeuft) return;
  // Ein gehaltenes Ergebnis gilt für seinen Clip. Wer einen anderen
  // wählt, bekommt wieder die Lagebeschreibung — die Zahlen von vorhin
  // gehörten zu einem anderen Stück Ton.
  if (gehalten) {
    if (clip()?.id === gehaltenFuer) return;
    gehalten = false;
    gehaltenFuer = null;
  }
  if (!an) {
    sage('Der Schalter schaltet die Quellentrennung ein. Vorgabe: aus.');
    return;
  }
  if (eintrag && !eintrag.verfuegbar) {
    sage(eintrag.grund);
    return;
  }
  if (!hat) {
    sage('Erst einen Clip wählen.');
    return;
  }
  sage('„Trennen" legt zwei neue Spuren an: harmonisch und perkussiv. '
    + '„Vier Instrumente" legt vier an: Gesang, Schlagzeug, Bass, Rest.');
}

// ── Der Schalter ────────────────────────────────────────────────────────

async function schalten() {
  const an = Boolean(el.an?.checked);
  // Wer den Schalter anfasst, will wissen, was jetzt gilt.
  gehalten = false;
  gehaltenFuer = null;
  try {
    const antwort = await fetch(
      `/stems-aktiv?an=${an ? 'true' : 'false'}&token=${encodeURIComponent(token())}`,
      { method: 'POST' },
    );
    if (!antwort.ok) {
      sage(`Nicht umgeschaltet: ${antwort.status} ${await antwort.text()}`, true);
      if (el.an) el.an.checked = !an;
      return;
    }
  } catch (fehler) {
    sage(`Nicht umgeschaltet: ${fehler}`, true);
    if (el.an) el.an.checked = !an;
    return;
  }
  await hole();
}

// ── Trennen ─────────────────────────────────────────────────────────────

async function trennen() {
  const c = clip();
  if (!c) return;
  auftrag += 1;
  const nummer = auftrag;
  laeuft = true;
  felder();
  const begonnen = performance.now();
  zaehler = window.setInterval(() => {
    sage(`Rechnet … ${zahl((performance.now() - begonnen) / 1000)} s — „Abbrechen" hört auf.`);
  }, 200);
  // Das Ergebnis wird gesammelt und erst nach `felder()` gesagt.
  let meldung = '';
  try {
    const antwort = await fetch(`/stems-trennen?pfad=${encodeURIComponent(c.pfad)}`
      + analyseMaterialAbfrage(c)
      + `&anbieter=${encodeURIComponent(kennung())}&auftrag=${nummer}`
      + `&token=${encodeURIComponent(token())}`, { method: 'POST' });
    if (!antwort.ok) {
      meldung = `Nicht getrennt: ${antwort.status} ${await antwort.text()}`;
      return;
    }
    const d = await antwort.json();
    if (!d.harmonisch || !d.perkussiv) {
      meldung = 'Nicht getrennt: die Engine nennt keine Dateien.';
      return;
    }
    const klage = haken?.uebernehmen?.(c.id, d) || '';
    if (klage) {
      meldung = `Getrennt, aber nicht übernommen: ${klage}`;
      return;
    }
    const kurz = d.material ? ` (${zahl(d.material.vonS)}–${zahl(d.material.bisS)} s der Quelle)`
      : d.gekuerzt ? ` (gerechnet über die ersten ${zahl(Number(d.fensterS) || 0, 0)} s)` : '';
    meldung = `Zwei Spuren${kurz} · harmonisch ${db(d.harmonischDb)} · `
      + `perkussiv ${db(d.perkussivDb)} · Differenz ${db(d.differenzDb)} · `
      + `${d.dauerMs} ms · ${bytes(d.arbeitBytes)}`;
    haken?.hinweis?.('Stems: zwei neue Spuren — Strg+Z nimmt sie zurück');
  } catch (fehler) {
    meldung = `Nicht getrennt: ${fehler}`;
  } finally {
    window.clearInterval(zaehler);
    laeuft = false;
    felder();
    if (meldung) sage(meldung, true);
  }
}

async function abbrechen() {
  // `laeuft` und nicht `auftrag`: Die Nummer beginnt bei der Uhr und ist immer
  // gesetzt.
  if (!laeuft) return;
  try {
    const antwort = await fetch(
      `/stems-abbruch?auftrag=${auftrag}&token=${encodeURIComponent(token())}`,
      { method: 'POST' },
    );
    const d = antwort.ok ? await antwort.json() : null;
    sage(d?.verworfen ? 'Abgebrochen.' : `Nicht abgebrochen: ${d?.grund || antwort.status}`, true);
  } catch (fehler) {
    sage(`Nicht abgebrochen: ${fehler}`, true);
  }
}

// ── Eine Modelldatei entfernen ──────────────────────────────────────────

async function modellEntfernen() {
  const name = el.modelle?.value || '';
  if (!name) return;
  // Dieselbe Reihenfolge wie beim Trennen und aus demselben Grund: `hole()`
  // ruft am Ende `felder()`, und das schriebe die Meldung sofort wieder zu.
  let meldung = '';
  try {
    const antwort = await fetch(
      `/stems-modell-entfernen?name=${encodeURIComponent(name)}`
      + `&token=${encodeURIComponent(token())}`,
      { method: 'POST' },
    );
    if (antwort.ok) {
      const d = await antwort.json();
      meldung = `${d.entfernt} entfernt — ${bytes(d.bytes)} frei.`;
    } else {
      meldung = `Nicht entfernt: ${antwort.status} ${await antwort.text()}`;
    }
  } catch (fehler) {
    meldung = `Nicht entfernt: ${fehler}`;
  }
  await hole();
  sage(meldung, true);
}

/**
 * Meldet, dass sich am Modell etwas geändert hat — anderer Clip, andere
 * Auswahl. Ruft `schnitt.js` bei jedem Zeichnen.
 */
export function stemsAuffrischen() {
  if (el.an) felder();
}
