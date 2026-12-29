/**
 * Das Ergebnis eines Exports und seine Kopie — die Entscheidungen der Exportkarte, ohne DOM.
 *
 * - Weicht das Ergebnis vom Wunsch der Karte ab, steht es da.
 * - Dass die Datei fertig ist, sagt der Beleg von der Platte: `dateien[].beleg` (Bytes, Frames, Rate, Kanäle), nach dem
 *   Veröffentlichen neu gelesen.
 */

/** Ob eine Datei Ton trägt (WAV, FLAC) — das Cue-Sheet ist Text. */
export function istTon(d) {
  return /\.(wav|flac)$/i.test(String(d?.pfad ?? ''));
}

/** Der Dateiname ohne Ordner. */
export function dateiName(pfad) {
  return String(pfad ?? '').split(/[\\/]/).pop() || String(pfad ?? '');
}

const ganz = (x) => Number.isSafeInteger(x) && x >= 0;

/** Ob der Beleg einer Datei trägt: Bytes immer, bei Ton dazu Frames, Rate und Kanäle. */
export function belegGilt(d) {
  const b = d?.beleg;
  if (!b || typeof b !== 'object' || !ganz(b.bytes) || b.bytes <= 0) return false;
  if (d.endpruefung !== undefined && (!d.endpruefung?.dekodiert
    || d.endpruefung.frames !== b.frames || d.endpruefung.abtastrate !== b.abtastrate
    || d.endpruefung.kanaele !== b.kanaele || d.endpruefung.bytes !== b.bytes)) return false;
  if (!istTon(d)) return true;
  return ganz(b.frames) && Number.isInteger(b.abtastrate) && b.abtastrate > 0
    && Number.isInteger(b.kanaele) && b.kanaele > 0;
}

/**
 * `alt` heisst: Diese Engine schickt weder Ziel noch Beleg. `bestaetigt` heisst: Die Engine nennt ihr Ziel, und jede
 * Datei hat einen Beleg.
 *
 * @param {object} ereignis `schnittFertig`
 * @returns {{alt: boolean, bestaetigt: boolean, fehlend: Array<{name: string, grund: string}>,
 * ziel: string|null, bereich: {vonTakt: number, bisTakt: number}|null}}
 */
export function ergebnisBeleg(ereignis) {
  const dateien = Array.isArray(ereignis?.dateien) ? ereignis.dateien : [];
  const alt = typeof ereignis?.ziel !== 'string';
  const fehlend = [];
  if (!alt) {
    for (const d of dateien) {
      if (belegGilt(d)) continue;
      const grund = typeof d?.belegFehler === 'string' && d.belegFehler ? d.belegFehler : 'kein Beleg von der Engine';
      fehlend.push({ name: dateiName(d?.pfad), grund });
    }
  }
  const b = ereignis?.bereich;
  const bereich = b && Number.isFinite(b.vonTakt) && Number.isFinite(b.bisTakt)
    ? { vonTakt: b.vonTakt, bisTakt: b.bisTakt } : null;
  return {
    alt,
    bestaetigt: !alt && dateien.length > 0 && fehlend.length === 0,
    fehlend,
    ziel: alt ? null : ereignis.ziel,
    bereich,
  };
}

/** Ein Takt als Anzeigewort — die Oberfläche zählt ab 1, das Modell ab 0. */
function taktWort(takt) {
  return (takt + 1).toFixed(2).replace(/\.?0+$/, '');
}

function bereichText(b) {
  return b ? `Takt ${taktWort(b.vonTakt)} bis ${taktWort(b.bisTakt)}` : 'ganze Fläche';
}

const ZIEL_WORT = { schnittmix: 'Schnittmix', mastermix: 'Mastermix' };

function gleicherBereich(a, b) {
  if (!a || !b) return !a && !b;
  return Math.abs(a.vonTakt - b.vonTakt) < 1e-6 && Math.abs(a.bisTakt - b.bisTakt) < 1e-6;
}

/**
 * Ohne offenes Projekt gibt es keinen: `null`.
 *
 * @returns {{projekt: string, revision: string}|null}
 */
export function gerenderterStand(ereignis) {
  const d = Array.isArray(ereignis?.dateien) ? ereignis.dateien[0] : null;
  const k = d?.renderHerkunft?.kontext;
  if (!k || typeof k.projekt !== 'string' || !k.projekt || typeof k.revision !== 'string' || !k.revision) return null;
  return { projekt: k.projekt, revision: k.revision };
}

/**
 * Der Kopfsatz des Ergebnisses: was die Engine gerendert hat.
 *
 * @param {object} ereignis `schnittFertig`
 * @param {{ziel?: string, bereich?: {vonTakt: number, bisTakt: number}|null}|null} wunsch was die Karte bestellt hat
 * @returns {{text: string, abweichung: boolean}}
 */
export function ergebnisKopf(ereignis, wunsch) {
  const beleg = ergebnisBeleg(ereignis);
  if (beleg.alt) {
    return { text: 'Diese Engine bestätigt Bereich, Klangziel und Datei nicht — die Zahlen stammen aus der Rechnung.', abweichung: false };
  }
  const ziel = ZIEL_WORT[beleg.ziel] ?? beleg.ziel;
  let text = `Von der Engine gerendert: ${bereichText(beleg.bereich)} · ${ziel}`;
  const stand = gerenderterStand(ereignis);
  if (stand) {
    const kurz = stand.revision.length > 12 ? `${stand.revision.slice(0, 12)}…` : stand.revision;
    text += ` · Projekt „${stand.projekt}“, Stand ${kurz}`;
  }
  let abweichung = false;
  if (wunsch) {
    const gewollt = [];
    if (typeof wunsch.ziel === 'string' && wunsch.ziel !== beleg.ziel) gewollt.push(ZIEL_WORT[wunsch.ziel] ?? wunsch.ziel);
    if (wunsch.bereich !== undefined && !gleicherBereich(wunsch.bereich ?? null, beleg.bereich)) {
      gewollt.push(bereichText(wunsch.bereich ?? null));
    }
    if (gewollt.length > 0) {
      abweichung = true;
      text += ` — gewählt war ${gewollt.join(' · ')}`;
    }
  }
  return { text, abweichung };
}

/** Eine Zahl mit Tausendertrennung (Leerzeichen): „1 536 044“. */
export function tausender(n) {
  return String(Math.round(Number(n) || 0)).replace(/\B(?=(\d{3})+(?!\d))/g, ' ');
}

const BIT_WORT = { 32: '32 Bit', 24: '24 Bit', 16: '16 Bit' };

/**
 * Die Zahlenzeile einer Datei aus ihrem Beleg: Länge aus Frames und Rate, Rate, Kanäle, Bits, Bytes. Ohne Beleg nennt
 * sie die Länge der Rechnung und sagt, dass nichts bestätigt ist.
 */
export function dateiZeile(d) {
  if (!belegGilt(d)) {
    const s = Number(d?.dauerS);
    return `${s > 0 ? `${s.toFixed(1)} s · ` : ''}nicht bestätigt`;
  }
  const b = d.beleg;
  if (!istTon(d)) return `${tausender(b.bytes)} Bytes`;
  const sekunden = b.frames / b.abtastrate;
  const rate = String(b.abtastrate / 1000).replace('.', ',');
  const kanaele = b.kanaele === 2 ? 'Stereo' : (b.kanaele === 1 ? 'Mono' : `${b.kanaele} Kanäle`);
  const bits = BIT_WORT[b.bits] ? ` · ${BIT_WORT[b.bits]}` : '';
  // Sekunden mit Punkt wie die Spitze daneben („-6.0 dBFS“) und wie die Zeile vor dem Beleg („4.0 s“); die Rate mit Komma
  // („44,1 kHz“) — in einer Zeile sollen zwei Zahlen derselben Art nicht verschieden geschrieben stehen.
  return `${sekunden.toFixed(2)} s · ${rate} kHz · ${kanaele}${bits} · ${tausender(b.bytes)} Bytes`;
}

// ── Die Kopie ──────────────────────────────────────────────────────────

/**
 * Die Phasen einer Kopie. Nur `gespeichert` heisst „Kopie gespeichert“, und dahin kommt nur ein bestätigtes Schreiben
 * mit der richtigen Bytezahl.
 */
export const KopiePhase = Object.freeze({
  BEREIT: 'bereit',
  LAEDT: 'laedt',
  UEBERGEBEN: 'uebergeben',
  GESPEICHERT: 'gespeichert',
  FEHLER: 'fehler',
});

/** Eine Kopie für eine Datei des Ergebnisses — oder `null`, wenn die Datei keinen Beleg hat (dann gibt es nichts Bestätigtes zu kopieren). */
export function neueKopie(d) {
  if (!belegGilt(d)) return null;
  return {
    pfad: String(d.pfad), name: dateiName(d.pfad), bytes: d.beleg.bytes,
    phase: KopiePhase.BEREIT, hinweis: '', gespeichertBytes: null,
  };
}

/** Der Klick: Ab jetzt wird übertragen; ein zweiter Klick wartet. */
export function kopieLaedt(k) {
  if (!k || k.phase === KopiePhase.LAEDT) return false;
  k.phase = KopiePhase.LAEDT;
  k.hinweis = '';
  return true;
}

export function kopieAbgebrochen(k) {
  k.phase = KopiePhase.BEREIT;
  k.hinweis = 'Speichern abgebrochen — es liegt keine Kopie vor';
}

/** Ein Fehlschlag mit seinem Grund. */
export function kopieFehler(k, grund) {
  k.phase = KopiePhase.FEHLER;
  k.hinweis = String(grund ?? '') || 'unbekannter Fehler';
}

/**
 * Das Ende der Übertragung. `weg` sagt, wie viel man weiss:
 *
 * - `'datei'`: Die Datei-API hat geschrieben und geschlossen, `bytes` ist die Grösse der gespeicherten Datei, neu
 *   gelesen.
 *
 * @param {object} k
 * @param {{weg: 'datei'|'browser', bytes: number}} ende
 */
export function kopieEnde(k, ende) {
  if (!k) return;
  const bytes = Number(ende?.bytes);
  if (ende?.weg === 'datei') {
    if (bytes === k.bytes) {
      k.phase = KopiePhase.GESPEICHERT;
      k.gespeichertBytes = bytes;
      k.hinweis = '';
    } else {
      kopieFehler(k, `unvollständig: ${tausender(bytes)} von ${tausender(k.bytes)} Bytes gespeichert`);
    }
    return;
  }
  if (ende?.weg === 'browser') {
    if (bytes !== k.bytes) {
      kopieFehler(k, `unvollständig übertragen: ${tausender(bytes)} von ${tausender(k.bytes)} Bytes`);
      return;
    }
    k.phase = KopiePhase.UEBERGEBEN;
    k.hinweis = 'an den Browser übergeben — ob er sie gespeichert hat, meldet er nicht';
    return;
  }
  kopieFehler(k, 'unbekannter Weg');
}

/** Der Satz zur Kopie. „Kopie gespeichert“ steht nur in der Phase `gespeichert`. */
export function kopieText(k) {
  if (!k) return 'Keine bestätigte Datei — nichts zum Herunterladen';
  switch (k.phase) {
    case KopiePhase.LAEDT: return 'Kopie wird übertragen …';
    case KopiePhase.GESPEICHERT:
      return `Kopie gespeichert · ${tausender(k.gespeichertBytes)} Bytes, vollständig · das Original bleibt im Exportordner`;
    case KopiePhase.FEHLER: return `Kopie nicht gespeichert — ${k.hinweis}`;
    case KopiePhase.UEBERGEBEN: return `Zum Herunterladen bereit — ${k.hinweis}`;
    default: return k.hinweis ? `Zum Herunterladen bereit · ${k.hinweis}` : 'Zum Herunterladen bereit';
  }
}

/** Die Adresse der Kopie an der Engine. */
export function kopieAdresse(pfad, token) {
  return `/exporte/datei?pfad=${encodeURIComponent(String(pfad))}&token=${encodeURIComponent(String(token ?? ''))}`;
}
