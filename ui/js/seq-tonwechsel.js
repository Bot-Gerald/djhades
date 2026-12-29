/**
 * Der Ton hat das Gerät gewechselt: was das Studio im Bericht der Engine liest und dazu sagt. Reine Rechnung, ohne
 * DOM.
 */

/** Der Name, wie man ihn sagt: „Lautsprecher (Treiber des Herstellers)“ heißt „Lautsprecher“. */
export function geraetKurz(name) {
  const ganz = String(name ?? '').trim();
  return ganz.replace(/\s*\(.*\)$/, '') || ganz;
}

/** Zwei Geräte in einem Satz: kurz, und mit ganzem Namen, wenn beide kurz gleich heißen („Lautsprecher“). */
export function geraetPaar(geraet, fehlt) {
  const name = geraetKurz(geraet) === geraetKurz(fehlt) ? n => String(n ?? '') : geraetKurz;
  return [name(geraet), name(fehlt)];
}

/**
 * `weg`: Die Ausgabe ist ausgefallen, und die Engine baut sie gerade neu. `geraet`: wohin der Ton zuletzt gewechselt hat.
 * `fehlt`: das gewählte Gerät, solange ein anderes für es einspringt.
 */
export function tonStand(audio) {
  const n = audio?.neuaufbau;
  return { weg: !!n?.laeuft, geraet: n?.geraet ?? null, fehlt: n?.wunschFehlt ?? null };
}

/** Ist der Ton gerade wieder da oder auf ein anderes Gerät gegangen? Der erste Bericht einer Seite ist kein Wechsel. */
export function tonGewechselt(vorher, jetzt) {
  if (!vorher || jetzt.weg) return false;
  return vorher.weg || (jetzt.geraet !== null && jetzt.geraet !== vorher.geraet);
}

/** Der Satz in der Standzeile. `takt` ab 0: wo das Stück angehalten hat, `null` ohne Lauf. Er passt bei 1536 px in den Dockkopf;
 * dass das gewählte Gerät fehlt, sagt daneben die Tonlampe, darum steht es nur da, wenn Platz ist. */
export function tonSatz({ geraet, fehlt }, takt = null) {
  const [hier, dort] = geraetPaar(geraet, fehlt), wo = geraet ? `Ton auf ${hier}` : 'Ton wieder da';
  return takt === null ? `${wo}${fehlt ? `, ${dort} fehlt` : ''}.` : `${wo}. Angehalten bei Takt ${takt + 1}.`;
}

/** Wie viele Statusberichte mit stehendem Herzschlag als „tot“ gelten. Berichte kommen zehnmal je Sekunde; fünf sind eine halbe
 * Sekunde, bei 10 ms Periode gut fünfzig ausgefallene Callbacks, dieselbe Größenordnung, mit der die Engine rechnet. Kleiner
 * wäre nervös: Ein einzelner verzögerter Bericht ist normal. */
export const HERZ_STILL_BERICHTE = 5;
/**
 * Erst nach drei Sekunden heißt es „neu starten“: Nach zwei Runden meldet der Wachhund der Engine den Stillstand selbst und baut
 * die Ausgabe neu.
 */
export const HERZ_RAT_BERICHTE = 30;

/**
 * Was der Warnstreifen sagt, wenn beim Start keine Ausgabe aufging (`hello.audioFehler`). Die Engine sucht weiter, und mit der
 * Kennung eines Endpunkts fängt niemand etwas an: Sie steht im Verlauf.
 */
export function startWarnung(grund) {
  if (!grund) return '';
  if (/Ausgabe-Endpunkt ist nicht verfügbar/.test(grund)) return 'Kein Ton: Das gewählte Ausgabegerät fehlt. Ich suche ein anderes …';
  if (/kein Standard-Ausgabegerät/.test(grund)) return 'Kein Ausgabegerät gefunden. Bitte Kopfhörer oder Lautsprecher anschließen.';
  return `Kein Ton: ${grund}`;
}

/** Was der Warnstreifen im Pult sagt, solange kein Ton kommt, sonst `null`. Den ersten Versuch zeigt allein die Gerätelampe: Er
 * dauert meist eine Sekunde, und der Streifen schöbe dafür das ganze Pult hinunter und wieder hinauf. */
export function tonWarnung(herzStill, neuaufbau) {
  if (neuaufbau?.laeuft) {
    const versuche = neuaufbau.versuche ?? 0;
    return versuche < 1 ? null : versuche < 3 ? 'Ausgabegerät weg. Ich suche ein anderes …'
      : 'Noch kein Ausgabegerät gefunden. Bitte Kopfhörer oder Lautsprecher anschließen.';
  }
  if (!(herzStill >= HERZ_STILL_BERICHTE)) return null;
  return herzStill < HERZ_RAT_BERICHTE ? 'Kein Ton. Die Engine prüft das Ausgabegerät …'
    : 'Kein Ton — der Audio-Thread antwortet nicht mehr. Meist ein verschwundenes Ausgabegerät. Engine neu starten.';
}
