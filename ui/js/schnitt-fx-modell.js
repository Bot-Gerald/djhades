import { SPUREFFEKTE, folgeGueltig, spurBeschreibung, spureffekt } from './spureffekte.js';
import { schritteGueltig } from './takttor-modell.js';

/** Reine Sicht auf Effekte der Root-Audiospuren im kanonischen Schnittprojekt. */

/**
 * Liefert Root-Audiospuren in der sichtbaren Reihenfolge des Hauptarrangements.
 * Spurplätze aus dem Legacy-Modell werden nur an dieser einen bestätigten Sicht gebunden.
 */
export function rootAudioTrackIds(doc) {
  const tracks = Array.isArray(doc?.tracks) ? doc.tracks : [];
  const wurzel = Array.isArray(doc?.arrangements)
    ? doc.arrangements.find((a) => a?.id === doc.rootArrangementId)
    : null;
  if (!wurzel || !Array.isArray(wurzel.trackIds)) return [];
  const nachId = new Map(tracks.map((track) => [track?.id, track]));
  return wurzel.trackIds.filter((id) => {
    const track = nachId.get(id);
    return Boolean(track && (track.deckId === null || track.deckId === undefined)
      && track.content?.kind === 'audio');
  });
}

/** Effekte einer stabil adressierten Spur in der gespeicherten Reihenfolge. */
export function effekteVonSpur(doc, spurId) {
  const track = Array.isArray(doc?.tracks) ? doc.tracks.find((t) => t?.id === spurId) : null;
  const effekte = track?.channel?.effects;
  return Array.isArray(effekte) ? effekte.filter((e) => typeof e?.id === 'string') : [];
}

/** Eine Root-Spur, die noch in einem anderen Arrangement referenziert wird, ist kein gezieltes FX-Ziel. */
export function spurMehrfachGenutzt(doc, spurId) {
  return Array.isArray(doc?.arrangements) && doc.arrangements.some((a) => a?.id !== doc.rootArrangementId
    && Array.isArray(a?.trackIds) && a.trackIds.includes(spurId));
}

/** Vorwaerts erreichbare Ziele duerfen keine neue Quelle des Ausgangs sein. */
export function sidechainQuellen(doc, spurId) {
  const key = (port) => `${port?.kind}:${port?.id ?? ''}`;
  const kanten = [];
  for (const track of doc?.tracks ?? []) {
    for (const effekt of effekteVonSpur(doc, track.id)) {
      if (effekt.kind === 'compressor' && effekt.parameters?.sidechainTrackId) {
        kanten.push([`track:${effekt.parameters.sidechainTrackId}`, `track:${track.id}`]);
      }
    }
  }
  for (const route of doc?.routes ?? []) {
    if (route.enabled) kanten.push([key(route.from), key(route.to)]);
  }
  for (const clip of doc?.clips ?? []) {
    if (clip.content?.kind !== 'arrangement') continue;
    const child = doc?.arrangements?.find((a) => a.id === clip.content.arrangementId);
    for (const id of child?.trackIds ?? []) kanten.push([`track:${id}`, `track:${clip.trackId}`]);
  }
  const erreicht = new Set([`track:${spurId}`]);
  let vorher;
  do {
    vorher = erreicht.size;
    for (const [source, target] of kanten) if (erreicht.has(source)) erreicht.add(target);
  } while (erreicht.size !== vorher);
  return rootAudioTrackIds(doc).filter((id) => !erreicht.has(`track:${id}`) && !spurMehrfachGenutzt(doc, id));
}

export function effektName(art) {
  return spureffekt(art)?.name ?? ({
    echo: 'Echo',
    hall: 'Hall',
    filter: 'Filter',
    saturation: 'Sättigung',
    compressor: 'Kompressor',
    distortionChain: 'Verzerrer',
    movement: 'Bewegung',
    gate: 'Takttor',
  })[art] ?? `Unbekannter Effekttyp (${String(art ?? 'fehlt')})`;
}

/** Das Zeichen je Effektart (`symbole.js`): Mixer, Effektkette und Effektfenster zeigen dasselbe. */
export const FX_BILD = Object.freeze({echo: 'echo', hall: 'hall', filter: 'filter', saturation: 'kennweich', compressor: 'kurveknie', distortionChain: 'drive', movement: 'versatz', gate: 'tor',
  ...Object.fromEntries(Object.entries(SPUREFFEKTE).map(([art, t]) => [art, t.bild]))});

export function effektMischung(art) {
  if (spureffekt(art)) return { wort: 'Mischung', hilfe: spureffekt(art).mischung };
  if (art === 'distortionChain') {
    return { wort: 'Mischung', hilfe: 'Anteil des verzerrten Klangs über der Körpergrenze; der Bass darunter bleibt unberührt.' };
  }
  if (art === 'movement') {
    return { wort: 'Mischung', hilfe: 'Anteil des bewegten Klangs über 120 Hz; bei 50 % sind beide gleich laut, der Bass darunter steht fest.' };
  }
  return art === 'echo' || art === 'hall'
    ? { wort: 'Mischung', hilfe: 'Anteil des Effektsignals, der zugemischt wird.' }
    : { wort: 'Trocken/Nass', hilfe: '0 % gibt das unveränderte Signal aus, 100 % nur das bearbeitete Signal.' };
}

/** Explizite, zum Engine-Vertrag passende Bedienbeschreibung pro Effektart. */
export function effektParameter(art) {
  const mischung = effektMischung(art);
  const mix = { feld: 'mix', wort: mischung.wort, hilfe: mischung.hilfe, min: 0, max: 1, schritt: 0.01, einheit: '%' };
  if (spurBeschreibung(art)) return [mix, ...spurBeschreibung(art)];
  const echoHall = (felder) => [mix, ...felder, {
    feld: 'damping', wort: 'Dämpfung', hilfe: 'Dämpft die hohen Frequenzen der Wiederholungen.',
    min: 0, max: 1, schritt: 0.01, einheit: '%',
  }];
  if (art === 'echo') return echoHall([
    { feld: 'beats', wort: 'Abstand', hilfe: 'Zeit bis zur nächsten Wiederholung, in Viertelschlägen; die Verzögerung ist auf 2 s begrenzt.', min: 0, max: 8, schritt: 0.125, einheit: 'Schläge' },
    { feld: 'length', wort: 'Rückkopplung', hilfe: 'Anteil des Echos, der erneut zurückgeführt wird.', min: 0, max: 0.99, schritt: 0.01, einheit: '%' },
  ]);
  if (art === 'hall') return echoHall([
    { feld: 'length', wort: 'Raumgröße', hilfe: 'Größe des Hallraums.', min: 0, max: 1, schritt: 0.01, einheit: '%' },
  ]);
  if (art === 'filter') return [
    mix,
    { feld: 'mode', objekt: 'parameters', typ: 'auswahl', wort: 'Filterart', hilfe: 'Welche Frequenzen der Filter durchlässt.',
      optionen: [{ wert: 'lowpass', wort: 'Tiefpass' }, { wert: 'highpass', wort: 'Hochpass' }, { wert: 'bandpass', wort: 'Bandpass' }] },
    { feld: 'cutoffHz', objekt: 'parameters', typ: 'zahl', wort: 'Grenzfrequenz', hilfe: 'Grenzfrequenz des Filters.', min: 20, max: 20_000, schritt: 1, einheit: 'Hz' },
    { feld: 'resonanceQ', objekt: 'parameters', wort: 'Resonanz', hilfe: 'Resonanzgüte Q an der Grenzfrequenz.', min: 0.5, max: 4, schritt: 0.01, einheit: 'Q' },
  ];
  if (art === 'saturation') return [mix,
    { feld: 'driveDb', objekt: 'parameters', wort: 'Antrieb', hilfe: 'Stärke der Sättigung; 0 dB bleibt neutral.', min: 0, max: 24, schritt: 0.1, einheit: 'dB' },
  ];
  if (art === 'compressor') return [mix,
    { feld: 'thresholdDbfs', objekt: 'parameters', wort: 'Schwelle', hilfe: 'Pegel, ab dem die Kompression einsetzt.', min: -60, max: 0, schritt: 0.1, einheit: 'dBFS' },
    { feld: 'ratio', objekt: 'parameters', wort: 'Verhältnis', hilfe: 'Kompressionsverhältnis; 1:1 bleibt neutral.', min: 1, max: 20, schritt: 0.1, einheit: ':1' },
    { feld: 'attackMs', objekt: 'parameters', wort: 'Einschwingzeit', hilfe: 'Zeit bis die Kompression wirkt.', min: 0.1, max: 200, schritt: 0.1, einheit: 'ms' },
    { feld: 'releaseMs', objekt: 'parameters', wort: 'Rücklaufzeit', hilfe: 'Zeit bis die Kompression wieder nachlässt.', min: 1, max: 2_000, schritt: 1, einheit: 'ms' },
    { feld: 'kneeDb', objekt: 'parameters', wort: 'Übergang', hilfe: 'Weiche des Übergangs an der Schwelle.', min: 0, max: 24, schritt: 0.1, einheit: 'dB' },
    { feld: 'makeupDb', objekt: 'parameters', wort: 'Ausgleich', hilfe: 'Pegelkorrektur nach der Kompression; 0 dB ist neutral.', min: -24, max: 24, schritt: 0.1, einheit: 'dB' },
  ];
  // Der Verzerrer: alle Regler sind Schieber und damit im Zug zu hören; die Kette rampt jeden Wert.
  if (art === 'distortionChain') return [mix,
    { feld: 'splitHz', objekt: 'parameters', wort: 'Körpergrenze', hilfe: 'Darunter läuft der Bass trocken an der Verzerrung vorbei; ganz links aus.', min: 20, max: 300, schritt: 1, einheit: 'Hz' },
    { feld: 'bodyDb', objekt: 'parameters', wort: 'Körper', hilfe: 'Pegel des trockenen Basses unter der Grenze; ganz links aus.', min: -60, max: 6, schritt: 0.1, einheit: 'dB' },
    { feld: 'biteHz', objekt: 'parameters', wort: 'Biss', hilfe: 'Nimmt vor der Verzerrung Tiefen weg, damit sie beißt statt matscht; ganz links aus.', min: 20, max: 900, schritt: 1, einheit: 'Hz' },
    { feld: 'distortionDb', objekt: 'parameters', wort: 'Zerrung', hilfe: 'Wie stark verzerrt wird; der Pegel bleibt ausgeglichen.', min: 0, max: 40, schritt: 0.1, einheit: 'dB' },
    { feld: 'hardness', objekt: 'parameters', wort: 'Härte', hilfe: 'Anteil der harten zweiten Stufe; 0 % bleibt weich.', min: 0, max: 1, schritt: 0.01, einheit: '%' },
    { feld: 'asymmetry', objekt: 'parameters', wort: 'Schieflage', hilfe: 'Gerade Obertöne für Wärme; 0 % bleibt symmetrisch.', min: 0, max: 0.5, schritt: 0.01, einheit: '%' },
    { feld: 'toneHz', objekt: 'parameters', wort: 'Glanz', hilfe: 'Ab hier fallen die Höhen nach der Verzerrung weich ab (24 dB je Oktave).', min: 2_000, max: 16_000, schritt: 10, einheit: 'Hz' },
    { feld: 'tightness', objekt: 'parameters', wort: 'Straffung', hilfe: 'Lässt jeden Ton so kurz ausklingen wie ohne Verzerrung; über 50 % schneidet sie den Ausklang steiler.', min: 0, max: 1, schritt: 0.01, einheit: '%' },
  ];
  // Die Bewegung: Art und Stufen setzt das Rezept (`versteckt`), beide hängen aneinander. Umlauf im Takt ist eine Wahl
  // und keine Fahrt (`fest`); die übrigen vier gleiten live.
  if (art === 'movement') return [mix,
    { feld: 'mode', objekt: 'parameters', typ: 'auswahl', wort: 'Art', hilfe: '', versteckt: true, fest: true, optionen: BEWEGUNG_ARTEN },
    { feld: 'stages', objekt: 'parameters', typ: 'zahl', wort: 'Stufen', hilfe: '', min: 1, max: 12, schritt: 1, einheit: '', versteckt: true, fest: true },
    { feld: 'rateHz', objekt: 'parameters', wort: 'Tempo', hilfe: 'Wie schnell sich der Klang bewegt, solange kein Umlauf im Takt gewählt ist.', min: 0.02, max: 10, schritt: 0.01, einheit: 'Hz' },
    { feld: 'rateBeats', objekt: 'parameters', typ: 'zahl', wort: 'Umlauf im Takt', hilfe: 'Länge einer Bewegung in Schlägen, 4 ist ein Takt; 0 läuft frei nach dem Tempo darüber.', min: 0, max: 64, schritt: 0.25, einheit: 'Schläge', fest: true },
    { feld: 'depth', objekt: 'parameters', wort: 'Tiefe', hilfe: 'Wie weit die Bewegung ausschlägt.', min: 0, max: 1, schritt: 0.01, einheit: '%' },
    { feld: 'width', objekt: 'parameters', wort: 'Breite', hilfe: 'Wie weit links und rechts auseinanderlaufen; 0 % bleibt in der Mitte.', min: 0, max: 1, schritt: 0.01, einheit: '%' },
    { feld: 'color', objekt: 'parameters', wort: 'Farbe', hilfe: 'Links dunkler und hohl, rechts heller und schärfer; die Mitte ist neutral.', min: -1, max: 1, schritt: 0.01, einheit: '%' },
  ];
  // Das Takttor: Schritte, Auslöser und Wahlen stellt sein Schrittbild (`effekt-bild.js`), hier stehen die Regler,
  // die auch fahren können. Trocken/Nass ist die Tiefe.
  if (art === 'gate') return [{ ...mix, versteckt: true },
    { feld: 'depth', objekt: 'parameters', wort: 'Tiefe', hilfe: 'Wie weit das Tor schließt; bei 0 % bleibt der Klang unverändert.', min: 0, max: 1, schritt: 0.01, einheit: '%' },
    { feld: 'openMs', objekt: 'parameters', wort: 'Auf\u2060', hilfe: 'Wie weich das Tor aufgeht.', min: 1, max: 20, schritt: 0.5, einheit: 'ms' },
    { feld: 'closeMs', objekt: 'parameters', wort: 'Zu', hilfe: 'Wie weich das Tor zugeht.', min: 5, max: 200, schritt: 1, einheit: 'ms' },
    { feld: 'gloss', objekt: 'parameters', wort: 'Glanz', hilfe: 'Öffnet mit dem Tor auch die Höhen, bis zu vier Oktaven.', min: 0, max: 4, schritt: 0.05, einheit: 'Okt' },
    ...['stepCount', 'stepBeats', 'holdBeats'].map((feld) => ({ feld, objekt: 'parameters', wort: feld, hilfe: '', min: feld === 'stepCount' ? 1 : 0.0625, max: feld === 'stepCount' ? 32 : 4, schritt: 0.0625, einheit: '', versteckt: true, fest: true })),
  ];
  return null;
}

const BEWEGUNG_ARTEN = Object.freeze([{ wert: 'chorus', wort: 'Chorus' }, { wert: 'ensemble', wort: 'Ensemble' },
  { wert: 'phaser', wort: 'Phaser' }, { wert: 'flanger', wort: 'Flanger' }, { wert: 'tremolo', wort: 'Schweben' }]);
const BEWEGUNG_GRUND = { mode: 'chorus', stages: 2, rateHz: 0.863, rateBeats: 0, depth: 1, width: 1, color: 0 };
/** Die Rezepte der Bewegung: Sie wählen Art und Stufen mit. */
export const BEWEGUNG_REZEPTE = Object.freeze([
  { kennung: 'breit', wort: 'Breiter Chorus', mix: 0.5, parameters: { ...BEWEGUNG_GRUND } },
  { kennung: 'dicht', wort: 'Doppelter Chorus', mix: 0.5, parameters: { ...BEWEGUNG_GRUND, stages: 3, rateHz: 0.513 } },
  { kennung: 'streicher', wort: 'Streicher-Ensemble', mix: 0.6, parameters: { ...BEWEGUNG_GRUND, mode: 'ensemble', rateHz: 0.75 } },
  { kennung: 'phaser', wort: 'Langsamer Phaser', mix: 0.5, parameters: { ...BEWEGUNG_GRUND, mode: 'phaser', stages: 6, rateHz: 0.1, rateBeats: 16, width: 0.5, color: 0.4 } },
  { kennung: 'tiefer-phaser', wort: 'Tiefer Phaser', mix: 0.5, parameters: { ...BEWEGUNG_GRUND, mode: 'phaser', stages: 12, rateHz: 0.05, rateBeats: 32, width: 0.3, color: 0.6 } },
  { kennung: 'strahl', wort: 'Düse', mix: 0.5, parameters: { ...BEWEGUNG_GRUND, mode: 'flanger', rateHz: 0.06, rateBeats: 32, width: 0.2, color: 0.5 } },
  { kennung: 'schweben', wort: 'Schweben im Takt', mix: 1, parameters: { ...BEWEGUNG_GRUND, mode: 'tremolo', rateHz: 2, rateBeats: 1, depth: 0.8 } },
  { kennung: 'zerhackt', wort: 'Zittern im Sechzehntel', mix: 1, parameters: { ...BEWEGUNG_GRUND, mode: 'tremolo', rateHz: 8, rateBeats: 0.25, depth: 1, width: 0, color: 0.5 } },
]);
/** Der Name der Art in den Parametern, oder leer. */
export const bewegungArtName = (parameters) => BEWEGUNG_ARTEN.find((a) => a.wert === parameters?.mode)?.wort ?? '';
/** Die Rezepte einer Effektart (Verzerrer, Bewegung, Spureffekte) oder null. */
export const effektRezepte = (art) => spureffekt(art)?.rezepte ?? ({ distortionChain: VERZERRER_REZEPTE, movement: BEWEGUNG_REZEPTE })[art] ?? null;
/** Die Tat eines Rezepts, oder null (Art ohne Rezepte, unbekanntes Rezept). */
export function effektRezeptTat(effekt, kennung) {
  const rezept = effektRezepte(effekt?.kind)?.find((r) => r.kennung === kennung);
  // Was ein Rezept nicht nennt, bleibt stehen: Grundton und Akkord gehören zum Stück.
  return rezept ? { mix: rezept.mix, parameters: { ...effekt.parameters, ...rezept.parameters } } : null;
}

/**
 * Ein Rezept setzt Mischung und alle acht Regler in einer Tat; die Namen sind neutral. Doppellinie ist die zweite, eine
 * Oktave höhere Spur einer Acid-Linie: ohne Körper, damit der Bass nicht doppelt kommt. Unverzerrt zerrt nicht: Es legt
 * die saubere Spur neben eine verzerrte, ohne dass sich beide im Bass auslöschen (allein höchstens 0,08 dB anders).
 */
const VERZERRER_GRUND = { splitHz: 150, bodyDb: 0, biteHz: 500, distortionDb: 24, hardness: 0.25, asymmetry: 0.15, toneHz: 6_500, tightness: 0.5 };
export const VERZERRER_REZEPTE = Object.freeze([
  { kennung: 'kreischend', wort: 'Kreischend', mix: 0.8, parameters: { ...VERZERRER_GRUND, distortionDb: 27 } },
  { kennung: 'knurrend', wort: 'Knurrend', mix: 0.6, parameters: { ...VERZERRER_GRUND, distortionDb: 33, hardness: 0.6, toneHz: 4_500 } },
  { kennung: 'rau-und-rund', wort: 'Rau und rund', mix: 0.8, parameters: { ...VERZERRER_GRUND, distortionDb: 15, hardness: 0, asymmetry: 0.3, toneHz: 8_000 } },
  { kennung: 'doppellinie', wort: 'Doppellinie', mix: 0.8, parameters: { ...VERZERRER_GRUND, distortionDb: 27, bodyDb: -60 } },
  { kennung: 'unverzerrt', wort: 'Unverzerrt', mix: 0.01, parameters: { splitHz: 150, bodyDb: 0, biteHz: 20, distortionDb: 0, hardness: 0, asymmetry: 0, toneHz: 16_000, tightness: 0 } },
]);

/** Die Tat eines Rezepts für einen Verzerrer, oder null (fremde Art, unbekanntes Rezept). */
export function verzerrerRezeptTat(effekt, kennung) {
  const rezept = VERZERRER_REZEPTE.find((r) => r.kennung === kennung);
  if (effekt?.kind !== 'distortionChain' || !rezept) return null;
  return { mix: rezept.mix, parameters: { ...rezept.parameters } };
}

/** Eine Wahl kennt ihre Optionen, eine Folge jede Mischung ihrer Buchstaben. */
const wahlKennt = (d, wert) => (d.folge ? folgeGueltig(wert) : d.optionen.some((option) => option.wert === wert));

/** Unvollstaendige neue Typpayloads bleiben unangetastet, statt fehlende Werte zu erfinden. */
export function effektParameterVollstaendig(effekt) {
  const beschreibungen = effektParameter(effekt?.kind);
  if (!beschreibungen) return false;
  const parameterFelder = beschreibungen.filter((d) => d.objekt === 'parameters');
  if (!parameterFelder.length) return true;
  if (!effekt.parameters || typeof effekt.parameters !== 'object' || Array.isArray(effekt.parameters)) return false;
  let extras = Object.keys(effekt.parameters).filter((key) => !parameterFelder.some((p) => p.feld === key));
  if (effekt.kind === 'gate') {
    const spur = effekt.parameters.sourceTrackId;
    if (!schritteGueltig(effekt.parameters.steps) || (spur != null && (typeof spur !== 'string' || !spur.trim()))) return false;
    extras = extras.filter((key) => !['steps', 'sourceTrackId', 'sourceVoice'].includes(key));
  }
  if (effekt.kind === 'saturation') {
    if (![undefined, 1, 2].includes(effekt.parameters.fassung)) return false;
    extras = extras.filter((key) => key !== 'fassung');
  }
  if (extras.some((key) => key !== 'sidechainTrackId' || effekt.kind !== 'compressor')
    || (extras.length && effekt.parameters.sidechainTrackId != null
      && (typeof effekt.parameters.sidechainTrackId !== 'string' || !effekt.parameters.sidechainTrackId.trim()))) return false;
  return parameterFelder.every((d) => {
    const wert = effekt?.parameters?.[d.feld];
    // Ein Regler, der nach seiner Art dazukam, fehlt in älteren Projekten; dort gilt seine Vorgabe (`spurWerte`).
    if (d.spaeter && wert === undefined) return true;
    return d.typ === 'auswahl' ? wahlKennt(d, wert) : Number.isFinite(wert) && wert >= d.min && wert <= d.max;
  });
}

/** Kennzeichnet den alten Echo-Rohwert oberhalb der DSP-Begrenzung ohne ihn umzuschreiben. */
export function effektWertGrenzhinweis(effekt, beschreibung) {
  const roh = effekt?.[beschreibung?.feld];
  if (effekt?.kind !== 'echo' || beschreibung?.feld !== 'length'
    || !Number.isFinite(roh) || roh <= 0.99) return null;
  const prozent = (wert) => `${String(Math.round(wert * 1_000) / 10).replace('.', ',')} %`;
  return `Gespeichert: ${prozent(roh)}. Wirksam sind höchstens 99 %; solange du den Regler nicht änderst, bleibt der gespeicherte Wert erhalten.`;
}

/** Baut den atomaren Vollersatz nur aus einem vollstaendigen, gueltigen GET-Stand. */
export function effektParameterSetzen(effekt, feld, wert) {
  const beschreibungen = effektParameter(effekt?.kind);
  if (!beschreibungen || !effektParameterVollstaendig(effekt)) return null;
  if (effekt.kind === 'compressor' && feld === 'sidechainTrackId') {
    if (wert !== null && (typeof wert !== 'string' || !wert.trim())) return null;
    const parameters = { ...effekt.parameters };
    if (wert === null) delete parameters.sidechainTrackId;
    else parameters.sidechainTrackId = wert;
    return parameters;
  }
  const ziel = beschreibungen.find((d) => d.objekt === 'parameters' && d.feld === feld);
  if (!ziel) return null;
  const gueltig = ziel.typ === 'auswahl' ? wahlKennt(ziel, wert) : Number.isFinite(wert) && wert >= ziel.min && wert <= ziel.max;
  if (!gueltig) return null;
  const voll = { ...effekt.parameters };
  return { ...voll, [feld]: wert };
}
