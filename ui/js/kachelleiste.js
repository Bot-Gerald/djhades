// Aufbau, 28 px hoch, klebend an der Stelle des Reiterbands:
//
//   links   Anordnen (an/aus), Rückgängig, Wiederholen — der vorhandene Ring
//   Mitte   ein Chip je Kachel, die auf dem Blatt liegt, in Blattreihenfolge
//           (nach Zeile, dann Spalte), Decks und Mixer eingeschlossen
//   rechts  hinter einem Strich die Ablage: dieselben Chips, gedämpft und mit
//           Umriss, für alles, was nicht auf dem Blatt liegt

import * as panels from './panels.js';
import * as lineal from './blattleiste.js';

/** Ab so vielen Pixeln Weg ist ein Druck ein Zug und kein Klick. */
const ZUG_SCHWELLE = 5;

/** @type {HTMLElement | null} */
let leiste = null;
let zuletzt = '';
/** Ein laufender Chip-Zug, oder `null`. */
let zug = null;
let melden = () => {};

function knopf(klasse, text, titel) {
  const b = document.createElement('button');
  b.type = 'button';
  b.className = klasse;
  b.textContent = text;
  if (titel) b.title = titel;
  return b;
}

/** Holt eine Kachel her und zeigt sie: Ablage → Blatt, ins Bild, Fokus. */
function zeige(id) {
  panels.kachelHolen(id);
  const el = panels.kachelElement(id);
  if (!(el instanceof HTMLElement)) return;
  el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  const kopf = el.querySelector(':scope > .panel-kopf');
  if (kopf instanceof HTMLElement && kopf.tabIndex >= 0) kopf.focus({ preventScroll: true });
}

function chip(eintrag, abgelegt) {
  const span = document.createElement('span');
  span.className = abgelegt ? 'kl-chip kl-abgelegt' : 'kl-chip';
  span.dataset.kachel = eintrag.id;
  if (eintrag.schwebt) span.dataset.schwebt = 'ja';
  const zeig = knopf('kl-zeig', eintrag.titel,
    abgelegt
      ? `${eintrag.titel} aufs Blatt holen — oder auf eine Stelle des Blatts ziehen`
      : `${eintrag.titel} zeigen — ziehen legt die Kachel woanders hin`);
  zeig.id = `kl-${eintrag.id}`;
  zeig.addEventListener('click', () => {
    if (zug?.gezogen) return;
    zeige(eintrag.id);
  });
  zeig.addEventListener('keydown', (e) => {
    if ((e.key === 'Delete' || e.key === 'Backspace') && !abgelegt) {
      e.preventDefault();
      panels.kachelAblegen(eintrag.id);
      // Der Fokus bleibt in der Leiste: auf dem Chip in der Ablage.
      document.getElementById(`kl-${eintrag.id}`)?.focus();
    }
  });
  zeig.addEventListener('pointerdown', (e) => zugBeginnen(e, eintrag.id, zeig));
  span.append(zeig);
  if (!abgelegt) {
    const weg = knopf('kl-weg', '×', `${eintrag.titel} in die Ablage legen`);
    weg.setAttribute('aria-label', `${eintrag.titel} in die Ablage legen`);
    weg.addEventListener('click', () => {
      panels.kachelAblegen(eintrag.id);
      document.getElementById(`kl-${eintrag.id}`)?.focus();
    });
    span.append(weg);
  }
  return span;
}

// ── Der Chip-Zug ─────────────────────────────────────────────────────────

function zugBeginnen(e, id, griff) {
  if (e.button !== 0 || !panels.leisteAktiv()) return;
  zug = { id, griff, x0: e.clientX, y0: e.clientY, gezogen: false, zeiger: e.pointerId };
  try { griff.setPointerCapture(e.pointerId); } catch { /* kein Zeiger mehr */ }
  griff.addEventListener('pointermove', zugBewegen);
  griff.addEventListener('pointerup', zugEnden);
  griff.addEventListener('pointercancel', zugAbbrechen);
  griff.addEventListener('lostpointercapture', zugAbbrechen);
  window.addEventListener('keydown', zugEscape, true);
}

function zugBewegen(e) {
  if (!zug) return;
  const dx = e.clientX - zug.x0;
  const dy = e.clientY - zug.y0;
  if (!zug.gezogen && Math.hypot(dx, dy) < ZUG_SCHWELLE) return;
  zug.gezogen = true;
  document.body.dataset.chipZug = 'ja';
  zug.griff.classList.add('kl-gezogen');
  zug.griff.style.transform = `translate(${Math.round(dx)}px, ${Math.round(dy)}px)`;
}

function zugAufraeumen() {
  if (!zug) return;
  const { griff } = zug;
  griff.removeEventListener('pointermove', zugBewegen);
  griff.removeEventListener('pointerup', zugEnden);
  griff.removeEventListener('pointercancel', zugAbbrechen);
  griff.removeEventListener('lostpointercapture', zugAbbrechen);
  window.removeEventListener('keydown', zugEscape, true);
  griff.classList.remove('kl-gezogen');
  griff.style.transform = '';
  delete document.body.dataset.chipZug;
}

function zugEnden(e) {
  if (!zug) return;
  const { id, gezogen } = zug;
  zugAufraeumen();
  if (gezogen) {
    // Der Klick, den der Browser nach `pointerup` schickt, soll nicht auch
    // noch „zeigen“ — darum bleibt `zug` bis nach dem Klick stehen.
    zug = { gezogen: true };
    setTimeout(() => { zug = null; }, 0);
    const ok = panels.kachelAnStelle(id, e.clientX, e.clientY);
    if (!ok) melden('Chip ausserhalb des Blatts losgelassen — nichts verändert.');
    return;
  }
  zug = null;
}

function zugAbbrechen() {
  if (!zug || !zug.griff) return;
  const war = zug.gezogen;
  zugAufraeumen();
  zug = war ? { gezogen: true } : null;
  if (war) setTimeout(() => { zug = null; }, 0);
}

function zugEscape(e) {
  if (e.key !== 'Escape' || !zug?.griff) return;
  e.preventDefault();
  e.stopPropagation();
  const { griff, zeiger } = zug;
  zugAbbrechen();
  try { griff.releasePointerCapture(zeiger); } catch { /* schon frei */ }
  melden('Zug abgebrochen.');
}

// ── Zeichnen ─────────────────────────────────────────────────────────────

/** Zeichnet die Leiste aus dem Blattzustand. Läuft nach jedem Anwenden. */
export function zeichne() {
  if (!leiste || zug?.griff) return;
  const stand = panels.kachelleisteStand();
  leiste.hidden = !stand.aktiv;
  if (!stand.aktiv) { zuletzt = ''; return; }
  const anordnen = lineal.anordnenAn();
  const marke = JSON.stringify([stand.liegt, stand.ablage, anordnen]);
  if (marke === zuletzt) return;
  zuletzt = marke;

  const fokusId = document.activeElement instanceof HTMLElement && leiste.contains(document.activeElement)
    ? document.activeElement.id || document.activeElement.className
    : '';

  const werkzeug = document.createElement('span');
  werkzeug.className = 'kl-werkzeug';
  const an = knopf('kl-knopf', 'Anordnen', 'Linien des Blatts ziehen, teilen, verschmelzen');
  an.id = 'kl-anordnen';
  an.setAttribute('aria-pressed', String(anordnen));
  an.addEventListener('click', () => { lineal.anordnenUmschalten(); zuletzt = ''; zeichne(); });
  const zurueck = knopf('kl-knopf', 'Zurück', 'Letzte Änderung am Blatt zurücknehmen (Strg+Z)');
  zurueck.id = 'kl-zurueck';
  zurueck.addEventListener('click', () => panels.rueckgaengig());
  const vor = knopf('kl-knopf', 'Wieder', 'Zurückgenommene Änderung wiederholen (Strg+Umschalt+Z)');
  vor.id = 'kl-wieder';
  vor.addEventListener('click', () => panels.wiederherstellen());
  werkzeug.append(an, zurueck, vor);

  const chips = document.createElement('span');
  chips.className = 'kl-chips';
  chips.setAttribute('role', 'group');
  chips.setAttribute('aria-label', 'Auf dem Blatt');
  for (const e of stand.liegt) chips.append(chip(e, false));

  const ablage = document.createElement('span');
  ablage.className = 'kl-ablage';
  ablage.setAttribute('role', 'group');
  ablage.setAttribute('aria-label', 'Ablage\u2060');
  const ablageTitel = document.createElement('span');
  ablageTitel.className = 'kl-ablage-titel';
  ablageTitel.textContent = stand.ablage.length ? 'Ablage\u2060' : 'Ablage leer';
  ablage.append(ablageTitel);
  for (const e of stand.ablage) ablage.append(chip(e, true));

  leiste.replaceChildren(werkzeug, chips, ablage);
  if (fokusId) {
    const ziel = document.getElementById(fokusId) ?? leiste.querySelector(`.${fokusId.split(' ')[0]}`);
    if (ziel instanceof HTMLElement) ziel.focus({ preventScroll: true });
  }
}

/**
 * Baut die Leiste neben das Reiterband und meldet sich bei `panels` an.
 * @param {(satz: string) => void} [melder]
 */
export function starte(melder) {
  if (typeof melder === 'function') melden = melder;
  const band = document.querySelector('.reiter');
  if (!(band instanceof HTMLElement) || document.querySelector('.kachelleiste')) return;
  leiste = document.createElement('nav');
  leiste.className = 'kachelleiste';
  leiste.setAttribute('aria-label', 'Blattleiste');
  leiste.hidden = true;
  band.after(leiste);
  panels.setzeLeistenZeichner(zeichne);
  zeichne();
}
