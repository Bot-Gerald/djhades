/**
 * Benannte Anordnungen und Pinnwand im Datenordner der Engine sichern.
 *
 * Der Browserspeicher bleibt der Arbeitsplatz (`hades-archiv`, `hades-pinnwand`). Hier steht
 * nur der ausdrückliche Weg daneben: `PUT /anordnungen` schreibt beides in eine Datei
 * (`<HADES_DATEN>/anordnungen.json`, atomar, Hülle Version 1), `GET /anordnungen` holt es
 * zurück.
 */

import { layoutArchivStand, layoutArchivErsetzen } from './panels.js';
import { wandStand, wandErsetzen } from './pinnwand.js';
import { token } from './websocket.js';

/** Die Fassung der Hülle, die diese Oberfläche schreibt. */
export const SICHERUNG_VERSION = 1;

function adresse() {
  return '/anordnungen?token=' + encodeURIComponent(token());
}

/** Ein Satz aus einer Absage der Route, sonst der Status. */
async function absage(antwort) {
  const text = (await antwort.text().catch(() => '')).trim();
  return text || `Antwort ${antwort.status}`;
}

/**
 * Schreibt alle benannten Layouts und die Pinnwand in den Datenordner.
 * @returns {Promise<{ok: boolean, grund: string}>}
 */
export async function sichern() {
  const layouts = layoutArchivStand();
  const koerper = JSON.stringify({ version: SICHERUNG_VERSION, layouts, pinnwand: wandStand() });
  const antwort = await fetch(adresse(), {
    method: 'PUT',
    headers: { 'content-type': 'application/json' },
    body: koerper,
  });
  if (!antwort.ok) return { ok: false, grund: 'Nicht gesichert: ' + await absage(antwort) };
  const q = await antwort.json();
  const n = Number(q.layouts) || 0;
  const karten = wandStand().karten.length;
  return {
    ok: true,
    grund: `Im Datenordner gesichert: ${n} ${n === 1 ? 'Layout' : 'Layouts'}, ${karten} ${karten === 1 ? 'Karte' : 'Karten'} der Pinnwand.`,
  };
}

/**
 * Holt Layouts und Pinnwand aus dem Datenordner und ersetzt damit die Ablage.
 * @returns {Promise<{ok: boolean, grund: string}>}
 */
export async function holen() {
  const antwort = await fetch(adresse(), { cache: 'no-store' });
  if (!antwort.ok) return { ok: false, grund: await absage(antwort) };
  const gesichert = await antwort.json();
  const pinnwand = gesichert.pinnwand && typeof gesichert.pinnwand === 'object' ? gesichert.pinnwand : null;
  let wandVorher = null;
  const ergebnis = layoutArchivErsetzen(gesichert.layouts, () => {
    if (wandVorher) wandErsetzen(wandVorher);
  });
  if (!ergebnis.ok) return ergebnis;
  // Eine Sicherung ohne Pinnwand lässt die Pinnwand, wie sie ist.
  if (pinnwand) wandVorher = wandErsetzen(pinnwand);
  const n = ergebnis.anzahl;
  const wann = Number(gesichert.gesichert) > 0
    ? ' (gesichert ' + new Date(Number(gesichert.gesichert)).toLocaleString('de-DE') + ')'
    : '';
  return {
    ok: true,
    grund: `Aus dem Datenordner geholt: ${n} ${n === 1 ? 'Layout' : 'Layouts'}${pinnwand ? ' und die Pinnwand' : ''}${wann}.`,
  };
}
