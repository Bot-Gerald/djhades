// Suchwörter ohne Treffer: Die Seite sagt, wo das Gesuchte wohnt, statt nur „Keine Einstellung
// gefunden.“

import { EINSTELLUNGS_ZIELE, einstellungsTreffer, suchText } from './einstellungen-katalog.js';

/**
 * Wo ein Ding wohnt, das keine Einstellung ist. `worte` sind Suchwörter (vor `suchText`), `ziel` ist
 * ein Name, den der Aufrufer kennt: `crossfader`, `tempo`, `master`, `bibliothek`, `sequenzer`,
 * `kuerzel` — oder `zeile:<Kennung>` für eine Zeile dieser Seite. Ohne `ziel` gibt es nur den Satz.
 */
export const VERWEISE = Object.freeze([
  { worte: ['crossfader', 'überblendung', 'ueberblendung', 'xfader', 'xfade'], satz: 'Den Crossfader bedient man im Mixer — er ist keine Einstellung.', ziel: 'crossfader', knopf: 'Zum Crossfader' },
  { worte: ['tempo', 'bpm', 'pitch', 'sync', 'synchron', 'synchronisieren', 'tonart', 'key', 'keylock', 'key-lock'], satz: 'Tempo, Sync und Tonart stehen am Deck — sie sind keine Einstellung.', ziel: 'tempo', knopf: 'Zum Tempo am Deck' },
  { worte: ['lautstärke', 'lautstaerke', 'volume', 'summenregler', 'gesamtlautstärke'], satz: 'Die Lautstärke regeln Summenregler und Kanalfader; den Kopfhörerpegel regelt der Mixer.', ziel: 'master', knopf: 'Zum Summenregler' },
  { worte: ['ordner', 'musikordner', 'musik', 'dateien', 'import', 'importieren'], satz: 'Musikordner fügt man in der Bibliothek hinzu.', ziel: 'bibliothek', knopf: 'Zur Bibliothek' },
  { worte: ['sequenzer', 'beat', 'beats', 'step', 'schritte', 'drum', 'drums'], satz: 'Der Sequenzer hat seine eigene Tafel — Muster und Klänge stellt man dort ein.', ziel: 'sequenzer', knopf: 'Zum Sequenzer' },
  { worte: ['tastatur', 'tastenkürzel', 'tastenkuerzel', 'kürzel', 'kuerzel', 'shortcut', 'shortcuts', 'maus', 'hilfe', 'tasten'], satz: 'Welche Taste was tut, zeigt die Kürzelkarte. Eigene Belegungen gibt es nicht.', ziel: 'kuerzel', knopf: 'Kürzelkarte zeigen' },
  { worte: ['schrift', 'schriftgröße', 'schriftgroesse', 'größe', 'groesse', 'grösser', 'kleiner'], satz: 'Grösser oder kleiner wird alles mit Strg + Rad oder Strg + Plus und Minus. Wie sich das Pult dabei verhält, stellt „Beim Zoomen anpassen“ ein.', ziel: 'zeile:zoom', knopf: 'Zu „Beim Zoomen anpassen“' },
]);

const VERWEIS_NACH_WORT = new Map(VERWEISE.flatMap((v) => v.worte.map((w) => [suchText(w), v])));

/**
 * Der Verweis zu einem Suchtext, oder `null`. Gilt nur, wenn ein Wort des Suchtexts ein Verweiswort
 * ist und die Suche selbst nichts findet — ein Treffer geht immer vor.
 * @param {string} text
 */
export function verweisFuer(text) {
  const worte = suchText(text).trim().split(/\s+/).filter(Boolean);
  if (!worte.length || einstellungsTreffer(text).length) return null;
  for (const w of worte) {
    const v = VERWEIS_NACH_WORT.get(w);
    if (v) return v;
  }
  return null;
}

/** Optimale Abstimmung nach Damerau (eine Vertauschung zählt einen Schritt). */
export function abstand(a, b) {
  const m = a.length, n = b.length;
  if (Math.abs(m - n) > 2) return 3;
  const d = Array.from({ length: m + 1 }, (_, i) => [i, ...Array(n).fill(0)]);
  for (let j = 1; j <= n; j++) d[0][j] = j;
  for (let i = 1; i <= m; i++) {
    for (let j = 1; j <= n; j++) {
      const kosten = a[i - 1] === b[j - 1] ? 0 : 1;
      d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + kosten);
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) d[i][j] = Math.min(d[i][j], d[i - 2][j - 2] + 1);
    }
  }
  return d[m][n];
}

/** Wie viele Zeichen ein Wort daneben liegen darf: unter vier keines, ab acht zwei. */
const toleranz = (laenge) => (laenge < 4 ? 0 : laenge < 8 ? 1 : 2);

/**
 * Die Wörter des Katalogs, wie sie geschrieben stehen (für die Anzeige), je in ihrer Suchform.
 * Aus Name, Titel, Untertitel und Suchwörtern — die Wörter, die die Suche selbst liest.
 */
function wortschatz(katalog) {
  const worte = new Map();
  for (const z of katalog) {
    for (const quelle of [z.name, z.titel, z.untertitel, z.suchworte]) {
      for (const roh of String(quelle ?? '').split(/[\s/·:,()]+/)) {
        const wort = roh.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '');
        if (wort.length < 4) continue;
        const form = suchText(wort);
        if (!worte.has(form)) worte.set(form, wort);
      }
    }
  }
  return worte;
}

/**
 * „Meinten Sie …?“ — ein Wort aus dem Katalog, das ein oder zwei Zeichen neben dem Suchwort liegt
 * und selbst etwas findet.
 * @param {string} text
 * @returns {string|null} das Wort, wie es im Katalog steht
 */
export function vorschlagFuer(text, katalog = EINSTELLUNGS_ZIELE) {
  const worte = suchText(text).trim().split(/\s+/).filter(Boolean);
  if (worte.length !== 1 || einstellungsTreffer(text, '', katalog).length) return null;
  const [w] = worte;
  const grenze = toleranz(w.length);
  if (!grenze) return null;
  let bestes = null;
  for (const [form, anzeige] of wortschatz(katalog)) {
    const d = abstand(w, form);
    if (d === 0 || d > grenze) continue;
    if (!einstellungsTreffer(anzeige, '', katalog).length) continue;
    if (!bestes || d < bestes.d || (d === bestes.d && form.length < bestes.form.length)) bestes = { d, form, anzeige };
  }
  return bestes?.anzeige ?? null;
}
