// Was an einem Audioweg wirklich läuft — gelesen aus dem, was die Engine meldet.

import { HERZ_STILL_BERICHTE } from './seq-tonwechsel.js';
import { wegBild } from './technik-bild.js';

/** Ab wie viel Millisekunden ohne Statusbericht die Lage als unbekannt gilt (zehn Berichte je Sekunde). */
export const BERICHT_ALT_MS = 2000;

const positiv = (v) => typeof v === 'number' && Number.isFinite(v) && v > 0;
const kHz = (rate) => (rate / 1000).toFixed(rate % 1000 === 0 ? 0 : 1).replace('.', ',') + ' kHz';
const kanalText = (n) => (n === 1 ? 'mono' : n + ' Kanäle');

/**
 * Ob die Engine gerade überhaupt etwas über die Ausgabe sagt. `null`, wenn ja; sonst der Grund.
 * @param {object} z
 */
function berichtFehlt(z) {
  if (!z.audio) return 'kein Statusbericht der Engine';
  if (positiv(z.alterMs) && z.alterMs > BERICHT_ALT_MS) return 'kein Statusbericht seit ' + Math.round(z.alterMs / 1000) + ' s';
  if (Number.isFinite(z.herzStill) && z.herzStill >= HERZ_STILL_BERICHTE) return 'Ausgabe steht: kein Herzschlag';
  const n = z.audio.neuaufbau;
  if (n?.laeuft === true) return (String(n.letzterGrund ?? '').trim() || 'Gerät weg') + ' · Neuaufbau läuft';
  return null;
}

/** Gilt das Profil aus `einstellungen` noch dem Stream, den der Bericht meldet? */
function profilVeraltet(z, profil) {
  const g = z.audio?.streamGeneration;
  return positiv(g) && positiv(profil?.streamGeneration) && profil.streamGeneration !== g;
}

/**
 * Die Lage eines Wegs, wie `wegBild` sie liest, plus die Zahlen des laufenden Streams.
 *
 * @param {'ausgabe'|'cue'|'booth'|'mikrofon'} weg
 * @param {object} z  Auszug aus dem Zustand der Oberfläche:
 *   verbunden, alterMs, herzStill — die Verbindung und das Alter des letzten Statusberichts
 *   audio, cue, booth, mic — `status.audio`, `status.cue`, `status.booth`, `status.mic`
 *   geraet, profil — `einstellungen.aktiv` und `einstellungen.geraeteprofil` (Hauptausgabe)
 *   cueAktiv, cueWeg, cueFehler, boothAktiv, boothWeg, boothFehler — aus `einstellungen`
 *   micFehler, micHinweis — der Grund aus Bericht oder Absage (`absageLage`)
 *   hinweis — ein Warnsatz des Aufrufers (Wunsch und Lauf weichen ab, viel Latenz)
 * @returns {{verbunden: boolean, laeuft: boolean, geraet: string, route: string, fehler: string, hinweis: string, zahlen: string}}
 */
export function geraeteLage(weg, z = {}) {
  const lage = { verbunden: Boolean(z.verbunden), laeuft: false, geraet: '', route: '', fehler: '', hinweis: String(z.hinweis ?? '').trim(), zahlen: '' };
  if (!lage.verbunden) return lage;
  if (weg === 'mikrofon') {
    // Der Eingang steht als einziger mit Gerät, Rate und Kanalzahl im Bericht.
    const mic = z.mic;
    lage.fehler = String(z.micFehler ?? mic?.fehler ?? '').trim();
    if (!mic) { lage.fehler ||= 'kein Statusbericht der Engine'; return lage; }
    lage.laeuft = mic.aktiv === true && !lage.fehler;
    lage.hinweis ||= String(z.micHinweis ?? '').trim();
    if (lage.laeuft) {
      lage.geraet = String(mic.geraet ?? '').trim() || 'Name nicht gemeldet';
      lage.zahlen = [positiv(mic.rate) ? kHz(mic.rate) : '', positiv(mic.kanaele) ? kanalText(mic.kanaele) : ''].filter(Boolean).join(' · ');
    }
    return lage;
  }
  const fehlt = berichtFehlt(z);
  if (fehlt) { lage.fehler = fehlt; return lage; }
  if (weg === 'ausgabe') {
    lage.laeuft = true;
    const a = z.audio;
    lage.zahlen = [positiv(a.abtastrate) ? kHz(a.abtastrate) : '', positiv(a.kanaele) ? kanalText(a.kanaele) : '',
      positiv(a.pufferFrames) ? a.pufferFrames + ' Frames' : ''].filter(Boolean).join(' · ');
    if (profilVeraltet(z, z.profil)) {
      lage.hinweis ||= 'Neu aufgebaut — welches Gerät jetzt läuft, meldet die Engine gleich';
      return lage;
    }
    lage.geraet = String(z.geraet ?? '').trim() || 'Name nicht gemeldet';
    return lage;
  }
  if (weg !== 'cue' && weg !== 'booth') return lage;
  // Die Generation prüft das Profil der HAUPTausgabe: Ein eigener Stream des Busses zählt seine eigene,
  // aber jeder Neuaufbau baut alle Ausgänge neu — und der Bericht nennt die des Hauptstreams.
  const bus = weg === 'cue'
    ? { aktiv: z.cueAktiv, route: z.cueWeg, fehler: z.cue?.fehler ?? z.cueFehler, bericht: z.cue }
    : { aktiv: z.boothAktiv, route: z.boothWeg, fehler: z.booth?.fehler ?? z.boothFehler, bericht: z.booth };
  // Der Grund aus dem Bericht ist der von jetzt; der aus `einstellungen` der vom Fragen.
  lage.fehler = String(bus.fehler ?? '').trim();
  if (lage.fehler) return lage;
  const route = String(bus.route ?? 'aus');
  lage.laeuft = route !== 'aus' && route !== '';
  if (!lage.laeuft) return lage;
  lage.route = route;
  if (profilVeraltet(z, z.profil)) {
    lage.hinweis ||= 'Neu aufgebaut — welcher Weg jetzt läuft, meldet die Engine gleich';
    return lage;
  }
  // Kanal 3/4 oder 5/6 desselben Streams: Es ist das Gerät der Hauptausgabe.
  lage.geraet = String(bus.aktiv ?? '').trim() || (route.startsWith('kanal') ? String(z.geraet ?? '').trim() : '') || 'Name nicht gemeldet';
  if (!bus.bericht) lage.hinweis ||= 'Der Statusbericht nennt diesen Weg nicht';
  return lage;
}

/**
 * Was die Kachel zeigt: das Bild der Technik-Tafel und, solange der Weg läuft, seine Zahlen.
 * @returns {{zustand: string, text: string, ansage: string, zahlen: string, hinweis: string}}
 */
export function geraeteZeile(weg, z = {}) {
  const lage = geraeteLage(weg, z);
  const bild = wegBild(weg, lage) ?? { zustand: 'unbekannt', text: '', ansage: '', zahlen: false, hinweis: '' };
  return { zustand: bild.zustand, text: bild.text, ansage: bild.ansage, hinweis: bild.hinweis ?? '', zahlen: bild.zahlen ? lage.zahlen : '' };
}
