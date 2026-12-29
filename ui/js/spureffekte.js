/**
 * Die Spureffekte der Oberfläche: je Art ein Eintrag.
 *
 * Daraus lesen das Modell (`schnitt-fx-modell.js`: Regler, Bereiche, Rezepte), die Folge (`effektfolge-modell.js`:
 * Vorgaben), die Fahrten, die Effektkette im Dock und das Effektfenster von Deck und Schnitt. Eine neue Art ist ein
 * Eintrag hier und ein Maler in `spureffekt-bilder.js`.
 */
import { hzText } from './frequenz.js';
import { GRUNDTOENE, VOKALE, clubfilterHz, schiebeHz } from './spureffekt-rechnen.js';
import { tonName } from './tonart.js';

const klemme = (w, a, b) => Math.max(a, Math.min(b, w));
/** Ein Regler: `[min, max, vorgabe]`, Schrittweite, Einheit, Hilfe; `mehr` trägt `log`, `stufen`, `schalter`, `nur`, `schreibe`. */
const r = (feld, wort, [min, max, vorgabe], schritt, einheit, hilfe, mehr = {}) => Object.freeze({feld, wort, min, max, vorgabe, schritt, einheit, hilfe, ...mehr});
const anteil = (feld, wort, vorgabe, hilfe, mehr) => r(feld, wort, [0, 1, vorgabe], 0.01, '%', hilfe, mehr);
const wahl = (feld, wort, hilfe, optionen) => Object.freeze({feld, wort, hilfe, optionen: optionen.map(([wert, w, lang = w]) => Object.freeze({wert, wort: lang, kurz: w}))});
/** Eine Folge von sechzehn Vokalen; die Optionen sind fertige Folgen, erlaubt ist jede. */
const folge = (...wie) => Object.freeze({...wahl(...wie), folge: true});
export const folgeGueltig = wert => typeof wert === 'string' && wert.length === 16 && [...wert].every(v => VOKALE.includes(v));
/** Die Formen eines Wurfs: wie lange die Vokale des Motivs stehen und wie oft es kommt, zusammen sechzehn Schritte. */
const WURFFORMEN = [[[1, 1, 1, 1], 4], [[2, 1, 1], 4], [[3, 3, 2], 2], [[1, 1, 1, 1, 1, 1, 1, 1], 2], [Array(16).fill(1), 1]];
/** Eine gewürfelte Folge: ein Motiv, das wiederkehrt und am Schluss anders ausgeht. Nachbarn im Motiv sind verschieden, sonst
 * hört man den Schritt nicht. */
export function wuerfleFolge(alt = '', zufall = Math.random) {
  const eins = aus => aus[Math.min(aus.length - 1, Math.floor(zufall() * aus.length))], ausser = (...weg) => eins([...VOKALE].filter(v => !weg.includes(v)));
  const [laengen, mal] = eins(WURFFORMEN), motiv = [ausser()];
  for (let i = 1; i < laengen.length; i++) motiv.push(ausser(motiv[i - 1], i === laengen.length - 1 ? motiv[0] : ''));
  const schluss = [...motiv.slice(0, -1), ausser(motiv.at(-1), motiv.at(-2))], schreibe = m => m.map((v, i) => v.repeat(laengen[i])).join('');
  const neu = schreibe(motiv).repeat(mal - 1) + schreibe(mal > 1 ? schluss : motiv);
  return neu === alt ? wuerfleFolge(alt, zufall) : neu;
}
const rezept = (kennung, wort, mix, parameters) => Object.freeze({kennung, wort, mix, parameters: Object.freeze(parameters)});

/** Zeiten im Takt mit punktierten und triolischen Werten, in Schlägen. */
export const TAKTZEITEN = Object.freeze([[1 / 6, '1/16 T'], [0.25, '1/16'], [1 / 3, '1/8 T'], [0.375, '1/16.'], [0.5, '1/8'], [2 / 3, '1/4 T'], [0.75, '1/8.'], [1, '1/4'],
  [4 / 3, '1/2 T'], [1.5, '1/4.'], [2, '1/2'], [3, '1/2.'], [4, '1/1']]);
/** Wie lange das Clubfilter für einen Hin- und Rückweg braucht, in Schlägen; „1 T“ ist ein Takt. */
const WEGZEITEN = Object.freeze([[0.25, '1/16'], [0.5, '1/8'], [0.75, '1/8.'], [1, '1/4'], [1.5, '1/4.'], [2, '1/2'], [4, '1 T'], [8, '2 T'], [16, '4 T']]);
/** Worauf die Körner im Takt fallen, in Schlägen. */
const KORNTAKT = Object.freeze([[0, 'frei'], [0.125, '1/32'], [1 / 6, '1/16 T'], [0.25, '1/16'], [1 / 3, '1/8 T'], [0.5, '1/8'], [1, '1/4']]);

// ── Clubfilter
/** Die Stellung des Griffs als Frequenz; `lang` nennt auch die Seite. */
export function griffText(p, parameter = null, lang = false) {
  const {art, hz} = clubfilterHz(p, parameter?.mode);
  return art === 'aus' ? 'aus' : `${lang && art !== 'form' ? `${art === 'tief' ? 'Tief' : 'Hoch'} ` : ''}${hzText(hz)}`;
}
/** Zwischen Tief, Band und Hoch: die nächste Form und wie weit der Regler schon bei ihr ist. */
const formText = p => (Math.abs(p) < 0.015 ? 'Band' : `${p < 0 ? 'Tief' : 'Hoch'}${Math.abs(p) > 0.985 ? '' : ` ${Math.round(Math.abs(p) * 100)}`}`);
const FILTER_GRUND = {mode: 'sweep', slope: 'steep', sweep: 0, resonance: 0.5, driveDb: 6, spreadOct: 0, morph: -1, waveDepth: 0, waveBeats: 1, follow: 0};
const CLUBFILTER = {
  name: 'Clubfilter', bild: 'clubfilter', nach: 'filter', mix: 1,
  mischung: 'Anteil des gefilterten Klangs; 100 % ist das ganze Filter.',
  hinweis: 'Links schließt der Tiefpass, rechts der Hochpass, in der Mitte bleibt der Klang unberührt. In der Art „Form“ stellt der Regler nur die Frequenz.',
  regler: [
    r('sweep', 'Filter', [-1, 1, 0], 0.001, '', 'Der eine Griff: links Tiefpass, rechts Hochpass, Mitte aus.', {schreibe: griffText}),
    anteil('resonance', 'Resonanz', 0.5, 'Hebt die Grenze heraus; über 90 % pfeift das Filter von selbst, im Pegel gefangen.'),
    r('driveDb', 'Biss', [0, 24, 6], 0.1, 'dB', 'Sättigung vor dem Filter; der Pegel bleibt ausgeglichen.'),
    r('spreadOct', 'Abstand', [0, 4, 0], 0.01, 'Okt', 'Rückt die beiden Filter auseinander; um 1,2 klingt es nach Vokal.'),
    r('morph', 'Form', [-1, 1, -1], 0.01, '%', 'Stufenlos von Tief über Band nach Hoch.', {nur: p => p?.mode === 'morph', schreibe: formText}),
    r('waveDepth', 'Tiefe', [-1, 1, 0], 0.01, '%', 'Bewegt das Filter im Takt: so weit fährt es in jedem Umlauf vom Griff weg und zurück. Auf dem Schlag steht es am Griff.', {spaeter: true}),
    r('waveBeats', 'Umlauf', [0, 16, 1], 0.0625, 'Schläge', 'Wie lange ein Hin- und Rückweg dauert.', {stufen: WEGZEITEN, spaeter: true}),
    r('follow', 'Folgt', [-1, 1, 0], 0.01, '%', 'Laute Schläge schieben das Filter vom Griff weg, danach fällt es zurück.', {spaeter: true}),
  ],
  wahlen: [wahl('mode', 'Art', 'Ein Griff mit Mitte, oder Frequenz und Form getrennt.', [['sweep', 'Griff'], ['morph', 'Form']]),
    wahl('slope', 'Steilheit', 'Beide Filter hintereinander oder nebeneinander.', [['steep', '24 dB'], ['gentle', '12 dB']])],
  modul: {breite: 300, spalten: 5, bild: ['sweep', 'resonance'], knoepfe: ['sweep', 'resonance', 'driveDb', 'spreadOct', 'mix', 'waveDepth', 'waveBeats', 'follow', 'morph']},
  rezepte: [
    rezept('offen', 'Offen', 1, {...FILTER_GRUND}),
    rezept('unter-wasser', 'Unter Wasser', 1, {...FILTER_GRUND, slope: 'gentle', sweep: -0.74, resonance: 0.3, driveDb: 3}),
    rezept('spitze', 'Singende Spitze', 1, {...FILTER_GRUND, sweep: -0.56, resonance: 0.84, driveDb: 10}),
    rezept('vor-dem-drop', 'Vor dem Drop', 1, {...FILTER_GRUND, sweep: 0.52, resonance: 0.6, driveDb: 8}),
    rezept('zwei-spitzen', 'Zwei Spitzen', 1, {...FILTER_GRUND, sweep: -0.62, resonance: 0.74, spreadOct: 2}),
    rezept('vokal', 'Vokal', 1, {...FILTER_GRUND, mode: 'morph', slope: 'gentle', sweep: -0.02, resonance: 0.7, spreadOct: 1.2, morph: 0}),
    rezept('kleiner-lautsprecher', 'Kleiner Lautsprecher', 1, {...FILTER_GRUND, mode: 'morph', sweep: 0.15, resonance: 0.25, driveDb: 12, spreadOct: 1.6, morph: 0}),
    rezept('wiegt-im-takt', 'Wiegt im Takt', 1, {...FILTER_GRUND, sweep: -0.66, resonance: 0.62, driveDb: 8, waveDepth: 0.34, waveBeats: 4, follow: 0.1}),
  ],
};

// ── Bandecho
const ECHO_GRUND = {medium: 'tape', timeBeats: 0.75, timeMs: 375, feedback: 0.45, wow: 0.35, flutter: 0.3, driveDb: 4, lowCutHz: 120, highCutHz: 5000, pingPong: 0, hold: 0, headOne: 0, headTwo: 0, headWidth: 0.6};
const BANDECHO = {
  name: 'Bandecho', bild: 'bandecho', nach: 'echo', mix: 0.3, lebt: true,
  mischung: 'Bis 50 % kommt das Echo dazu, darüber geht das Trockene zurück.',
  hinweis: 'Dreht man die Zeit, gleitet der Ton. Ab 100 % Rückkopplung schwingt das Band von selbst, im Pegel gefangen.',
  regler: [
    r('timeBeats', 'Zeit im Takt', [0, 4, 0.75], 0.0625, 'Schläge', 'Abstand der Wiederholungen im Takt, auch punktiert und triolisch; „frei“ folgt den Millisekunden.', {stufen: TAKTZEITEN}),
    r('timeMs', 'Zeit frei', [10, 2000, 375], 1, 'ms', 'Abstand in Millisekunden, solange keine Zeit im Takt gewählt ist.', {log: true, nur: p => !(p?.timeBeats > 0)}),
    anteil('feedback', 'Rückkopplung', 0.45, 'Wie viel jeder Wiederholung zurück aufs Band geht; ab 100 % hört es nicht mehr auf.', {max: 1.2}),
    anteil('wow', 'Leiern', 0.35, 'Langsames Schwanken der Bandgeschwindigkeit.'),
    anteil('flutter', 'Flattern', 0.3, 'Schnelles Zittern der Bandgeschwindigkeit.'),
    r('driveDb', 'Wärme', [0, 24, 4], 0.1, 'dB', 'Wie heiß Band oder Eimer bespielt werden: weich und dichter mit jedem Umlauf.'),
    r('lowCutHz', 'Tiefen', [20, 1000, 120], 1, 'Hz', 'Darunter nimmt jeder Umlauf Bass weg.', {log: true}),
    r('highCutHz', 'Höhen', [800, 16_000, 5000], 10, 'Hz', 'Darüber wird jeder Umlauf dunkler.', {log: true}),
    anteil('pingPong', 'Ping-Pong', 0, 'Die Wiederholungen wechseln die Seite.'),
    r('hold', 'Halten\u2060', [0, 1, 0], 1, '', 'Friert die Schleife ein: Sie läuft im Kreis, Neues kommt nicht mehr dazu.', {schalter: 'frost'}),
    anteil('headOne', 'Kopf 1', 0, 'Ein Tonkopf bei einem Drittel der Zeit, links.', {spaeter: true}),
    anteil('headTwo', 'Kopf 2', 0, 'Ein Tonkopf bei zwei Dritteln der Zeit, rechts.', {spaeter: true}),
    anteil('headWidth', 'Kopfbreite', 0.6, 'Wie weit die beiden Köpfe zur Seite rücken.', {spaeter: true}),
  ],
  wahlen: [wahl('medium', 'Speicher', 'Das Band bleibt gleich hell; Eimer werden dunkler, je länger die Zeit ist, und die Anschläge weicher.', [['tape', 'Band'], ['bucket', 'Eimer', 'Eimerkette']])],
  paare: {zeit: {takt: 'timeBeats', frei: 'timeMs', stufen: TAKTZEITEN, wort: 'Zeit', taste: 'Zeit im Takt', schlaege: (ms, bpm) => ms / 60_000 * bpm, frei_aus: (s, bpm) => klemme(Math.round(s * 60_000 / bpm), 10, 2000)}},
  modul: {breite: 344, spalten: 6, bild: ['zeit', 'feedback'], knoepfe: ['zeit', 'feedback', 'wow', 'flutter', 'driveDb', 'mix', 'headOne', 'headTwo', 'headWidth', 'pingPong', 'lowCutHz', 'highCutHz']},
  worte: {feedback: 'Feedback'},
  rezepte: [
    rezept('grund', 'Punktiertes Achtel', 0.3, {...ECHO_GRUND}),
    rezept('nachschlag', 'Kurzer Nachschlag', 0.35, {...ECHO_GRUND, timeBeats: 0, timeMs: 115, feedback: 0.12, wow: 0.2, driveDb: 8, lowCutHz: 90, highCutHz: 6500}),
    rezept('pendel', 'Weites Pendel', 0.35, {...ECHO_GRUND, feedback: 0.55, wow: 0.3, flutter: 0.2, driveDb: 3, lowCutHz: 200, highCutHz: 4200, pingPong: 1}),
    rezept('triolen', 'Rollende Triolen', 0.3, {...ECHO_GRUND, timeBeats: 1, feedback: 0.4, lowCutHz: 220, headOne: 0.85, headTwo: 0.7, headWidth: 0.8}),
    rezept('tiefe', 'Dunkle Tiefe', 0.35, {...ECHO_GRUND, timeBeats: 1.5, feedback: 0.68, wow: 0.5, flutter: 0.25, driveDb: 8, lowCutHz: 150, highCutHz: 1800, pingPong: 0.5}),
    rezept('altes-band', 'Altes Band', 0.4, {...ECHO_GRUND, timeBeats: 1, feedback: 0.5, wow: 0.8, flutter: 0.7, driveDb: 12, lowCutHz: 200, highCutHz: 3000}),
    rezept('eimerkette', 'Eimerkette', 0.35, {...ECHO_GRUND, medium: 'bucket', timeBeats: 0.5, feedback: 0.55, wow: 0.25, flutter: 0.1, driveDb: 6, lowCutHz: 100}),
    rezept('endlos', 'Ohne Ende', 0.25, {...ECHO_GRUND, feedback: 1.02, wow: 0.3, flutter: 0.2, driveDb: 6, lowCutHz: 180, highCutHz: 3500, pingPong: 0.3}),
  ],
};

// ── Verstärker
const AMP_GRUND = {channel: 'crunch', cabinet: 'stack', gain: 0.5, tightHz: 80, bass: 0.5, middle: 0.5, treble: 0.5, powerDb: 6, sag: 0.4, mic: 0.35, cleanHz: 20};
const VERSTAERKER = {
  name: 'Verstärker', bild: 'verstaerker', nach: 'saturation', mix: 1,
  mischung: 'Anteil des Verstärkers; das Trockene kommt zur selben Zeit an.',
  hinweis: 'Vorstufe, Klangregelung, Endstufe und Box, in jeder Stellung gleich laut. „Reine Tiefe“ lässt den Bass unverzerrt daneben laufen.',
  regler: [
    anteil('gain', 'Zerrung', 0.5, 'Wie heiß die drei Vorstufen laufen.'),
    r('tightHz', 'Straff', [20, 500, 80], 1, 'Hz', 'Nimmt Bass vor der Zerrung weg: Der Anschlag bleibt fest.', {log: true}),
    anteil('bass', 'Bässe', 0.5, 'Klangregelung hinter der Vorstufe.'),
    anteil('middle', 'Mitten', 0.5, 'Klangregelung hinter der Vorstufe; unten wird es hohl, oben singt es.'),
    anteil('treble', 'Höhen', 0.5, 'Klangregelung hinter der Vorstufe.'),
    r('powerDb', 'Endstufe', [0, 18, 6], 0.1, 'dB', 'Wie weit die Endstufe ausgesteuert ist: dichter und breiter.'),
    anteil('sag', 'Nachgeben', 0.4, 'Wie weit die Versorgung bei lautem Spiel nachgibt; der Ton atmet.'),
    anteil('mic', 'Mikrofon', 0.35, 'Von der Mitte der Membran (hell) zum Rand (dunkel).'),
    r('cleanHz', 'Reine Tiefe', [20, 300, 20], 1, 'Hz', 'Unterhalb läuft der Bass unverzerrt daneben; am linken Anschlag aus.', {log: true, schreibe: f => (f < 20.5 ? 'aus' : hzText(f))}),
  ],
  wahlen: [wahl('channel', 'Art', 'Fünf Klangfarben vom klaren Ton bis zur Wand.', [['crunch', 'Rau'], ['clean', 'Klar'], ['lead', 'Solo'], ['wall', 'Wand'], ['bass', 'Bass']]),
    wahl('cabinet', 'Box', 'Der Lautsprecher dahinter.', [['stack', 'Groß', 'Große Box, geschlossen'], ['combo', 'Offen', 'Offene Box'], ['tower', 'Turm', 'Bassturm'], ['direct', 'Ohne', 'Ohne Box']])],
  modul: {breite: 296, spalten: 5, bild: ['gain', 'treble'], knoepfe: ['gain', 'tightHz', 'powerDb', 'sag', 'mix', 'bass', 'middle', 'treble', 'mic', 'cleanHz']},
  worte: {cleanHz: 'Rein'},
  rezepte: [
    rezept('angezerrt', 'Angezerrt', 1, {...AMP_GRUND}),
    rezept('klarer-glanz', 'Klarer Glanz', 1, {...AMP_GRUND, channel: 'clean', cabinet: 'combo', gain: 0.35, tightHz: 60, treble: 0.65, powerDb: 4, sag: 0.3, mic: 0.2}),
    rezept('singendes-solo', 'Singendes Solo', 1, {...AMP_GRUND, channel: 'lead', gain: 0.65, tightHz: 110, middle: 0.75, powerDb: 8, sag: 0.55, mic: 0.45}),
    rezept('wand', 'Wand', 1, {...AMP_GRUND, channel: 'wall', gain: 0.7, tightHz: 150, bass: 0.6, middle: 0.3, treble: 0.6, sag: 0.15, mic: 0.4}),
    rezept('bass-mit-koerper', 'Bass mit Körper', 1, {...AMP_GRUND, channel: 'bass', cabinet: 'tower', gain: 0.55, tightHz: 40, bass: 0.55, powerDb: 7, cleanHz: 110}),
    rezept('kick-mit-zaehnen', 'Kick mit Zähnen', 0.6, {...AMP_GRUND, cabinet: 'direct', gain: 0.6, tightHz: 120, treble: 0.6, powerDb: 9, sag: 0.2, mic: 0.5, cleanHz: 140}),
    rezept('bissige-linie', 'Bissige Linie', 0.8, {...AMP_GRUND, cabinet: 'combo', gain: 0.75, tightHz: 170, middle: 0.65, treble: 0.6, powerDb: 10, mic: 0.25}),
    rezept('stimme-im-keller', 'Stimme im Keller', 0.9, {...AMP_GRUND, channel: 'clean', cabinet: 'combo', gain: 0.8, tightHz: 280, middle: 0.8, treble: 0.35, powerDb: 12, mic: 0.7}),
  ],
};

// ── Frequenzschieber
/** Die Stellung als Verschiebung in Hertz, mit Vorzeichen. */
function schiebeText(p, parameter) {
  const hz = schiebeHz(p, parameter?.range), a = Math.abs(hz);
  return a === 0 ? '0 Hz' : `${hz < 0 ? '−' : '+'}${a < 100 ? a.toFixed(a < 10 ? 2 : 1).replace('.', ',') : Math.round(a)} Hz`;
}
const SCHIEBER_GRUND = {range: 'fine', sideband: 'up', shift: 0.1, feedback: 0.45, loopMs: 6, spreadHz: 0.3};
const FREQUENZSCHIEBER = {
  name: 'Frequenzschieber', bild: 'frequenzschieber', nach: 'movement', mix: 0.5, lebt: true,
  mischung: 'Zur Hälfte gemischt schwebt und kreist es, ganz nass klingt nur das Verschobene.',
  hinweis: 'Alle Töne wandern um gleich viele Hertz. Mit Rückkopplung steigt oder fällt der Klang ohne Ende.',
  regler: [
    r('shift', 'Schieben\u2060', [-1, 1, 0.1], 0.001, '', 'Um wie viele Hertz alles wandert: fein bis 10 Hz, weit bis 2 kHz.', {schreibe: schiebeText}),
    anteil('feedback', 'Rückkopplung', 0.45, 'Schickt das Verschobene noch einmal hindurch; ab 100 % trägt es sich selbst, im Pegel gefangen.', {max: 1.2}),
    r('loopMs', 'Umlauf', [1, 500, 6], 0.1, 'ms', 'Kurz kreist es wie ein Kamm, lang wird es eine Treppe.', {log: true}),
    r('spreadHz', 'Schwebung', [0, 10, 0.3], 0.01, 'Hz', 'Links und rechts wandern verschieden schnell.'),
  ],
  wahlen: [wahl('range', 'Bereich', 'Fein zum Schweben und Kreisen, weit für Metall.', [['fine', 'Fein'], ['wide', 'Weit']]),
    wahl('sideband', 'Richtung', 'Welche Seite des Verschobenen klingt.', [['up', 'Gerade', 'Wie gestellt'], ['down', 'Spiegel', 'Umgekehrt'], ['both', 'Beide', 'Beide Seiten'], ['opposed', 'Gegen', 'Links hinauf, rechts hinab']])],
  modul: {breite: 322, bild: ['shift', 'feedback'], knoepfe: ['shift', 'feedback', 'loopMs', 'spreadHz', 'mix']},
  worte: {feedback: 'Feedback'},
  rezepte: [
    rezept('kreisen', 'Sanftes Kreisen', 0.5, {...SCHIEBER_GRUND}),
    rezept('endlos-hinauf', 'Endlos hinauf', 0.5, {...SCHIEBER_GRUND, shift: 0.03, feedback: 0.78, spreadHz: 0.1}),
    rezept('endlos-hinab', 'Endlos hinab', 0.5, {...SCHIEBER_GRUND, shift: -0.03, feedback: 0.78, spreadHz: 0.1}),
    rezept('gegenlaeufig', 'Gegenläufig', 0.5, {...SCHIEBER_GRUND, sideband: 'opposed', shift: 0.04, feedback: 0.65, loopMs: 9, spreadHz: 0}),
    rezept('metallglocke', 'Metallglocke', 0.6, {...SCHIEBER_GRUND, range: 'wide', shift: 0.42, feedback: 0.25, loopMs: 14, spreadHz: 2}),
    rezept('treppe', 'Treppe ins Licht', 0.45, {...SCHIEBER_GRUND, range: 'wide', shift: 0.17, feedback: 0.74, loopMs: 187, spreadHz: 1}),
    rezept('beide-seiten', 'Beide Seiten', 0.7, {...SCHIEBER_GRUND, range: 'wide', sideband: 'both', shift: 0.39, feedback: 0, spreadHz: 0}),
    rezept('schiefe-trommel', 'Schiefe Trommel', 1, {...SCHIEBER_GRUND, range: 'wide', shift: -0.15, feedback: 0.15, loopMs: 3, spreadHz: 0}),
  ],
};

// ── Körnerwolke
const WOLKE_GRUND = {pitchMode: 'free', grainMs: 90, density: 4, scatterMs: 250, pitchSemis: 0, pitchSpread: 0, reverse: 0.2, width: 0.7, hold: 0, gridBeats: 0};
const KOERNERWOLKE = {
  name: 'Körnerwolke', bild: 'koernerwolke', nach: 'hall', mix: 0.5, lebt: true,
  mischung: 'Bis 50 % kommt die Wolke dazu, darüber geht das Trockene zurück.',
  hinweis: 'Kurze Stücke aus den letzten zwei Sekunden, übereinander gestreut. „Halten“ lässt die Wolke stehen, wenn der Klang schon weiter ist.',
  regler: [
    r('grainMs', 'Länge', [10, 500, 90], 1, 'ms', 'Wie lang ein Korn klingt: kurz prasselt es, lang wird es eine Fläche.', {log: true}),
    r('density', 'Dichte', [0.25, 16, 4], 0.01, '×', 'Wie viele Körner im Mittel zugleich klingen; unter 1 tropft es.', {log: true}),
    r('scatterMs', 'Streuung', [0, 2000, 250], 1, 'ms', 'Wie weit die Körner in der Zeit zurückgreifen.'),
    r('pitchSemis', 'Tonhöhe', [-24, 24, 0], 1, 'HT', 'Tonhöhe aller Körner in Halbtönen.'),
    anteil('pitchSpread', 'Tonstreuung', 0, 'Frei: wie weit die Körner verstimmt sind. Oktaven und Quinten: wie oft ein Korn dorthin springt.'),
    anteil('reverse', 'Rückwärts', 0.2, 'Anteil der Körner, die rückwärts laufen.'),
    anteil('width', 'Breite', 0.7, 'Wie weit die Körner zwischen links und rechts verteilt sind.'),
    r('hold', 'Halten\u2060', [0, 1, 0], 1, '', 'Friert die Wolke ein: Neues kommt nicht mehr dazu, sie steht.', {schalter: 'frost'}),
    r('gridBeats', 'Takt\u2060', [0, 1, 0], 0.0625, 'Schläge', 'Die Körner fallen auf den Takt und wiederholen, was auf einem früheren Schlag klang; „frei“ streut sie.', {stufen: KORNTAKT, spaeter: true}),
  ],
  wahlen: [wahl('pitchMode', 'Raster', 'Worauf gestreute Tonhöhen einrasten.', [['free', 'Frei'], ['octaves', 'Oktaven'], ['fifths', 'Quinten', 'Quinten und Oktaven']])],
  modul: {breite: 300, spalten: 5, bild: ['grainMs', 'density'], knoepfe: ['grainMs', 'density', 'scatterMs', 'gridBeats', 'mix', 'pitchSemis', 'pitchSpread', 'reverse', 'width']},
  worte: {pitchSpread: 'Ton ±'},
  rezepte: [
    rezept('nebel', 'Feiner Nebel', 0.5, {...WOLKE_GRUND}),
    rezept('glasregen', 'Glasregen', 0.4, {...WOLKE_GRUND, pitchMode: 'octaves', grainMs: 45, density: 1.2, scatterMs: 800, pitchSemis: 12, pitchSpread: 0.5, reverse: 0.1, width: 1}),
    rezept('rueckwaerts', 'Rückwärts atmen', 0.6, {...WOLKE_GRUND, grainMs: 320, density: 4, scatterMs: 900, reverse: 1, width: 0.6, gridBeats: 1}),
    rezept('zerfall', 'Zerfall', 0.6, {...WOLKE_GRUND, grainMs: 25, density: 0.6, scatterMs: 1500, pitchSpread: 0.4, reverse: 0.5, width: 1}),
    rezept('breite-flaeche', 'Breite Fläche', 0.5, {...WOLKE_GRUND, pitchMode: 'octaves', grainMs: 400, density: 12, scatterMs: 1200, pitchSpread: 0.25, width: 1}),
    rezept('quintenhimmel', 'Quintenhimmel', 0.45, {...WOLKE_GRUND, pitchMode: 'fifths', grainMs: 180, density: 5, scatterMs: 900, pitchSpread: 0.8, width: 1}),
    rezept('tiefer-grund', 'Tiefer Grund', 0.4, {...WOLKE_GRUND, grainMs: 220, density: 6, scatterMs: 350, pitchSemis: -12, reverse: 0, width: 0.3}),
    rezept('stotterkorn', 'Stotterkorn', 1, {...WOLKE_GRUND, grainMs: 60, density: 2.5, scatterMs: 120, reverse: 0, width: 0, gridBeats: 0.25}),
  ],
};

// ── Sprechen
const SPRECH_GRUND = {vowels: 'aoieaoieaoieaoie', throat: 0, clarity: 0.5, glideMs: 12, stepBeats: 0.25};
const SPRECHEN = {
  name: 'Sprechen', bild: 'vokal', nach: 'movement', mix: 0.7, lebt: true,
  mischung: 'Anteil der Stimme über 200 Hz; darunter bleibt alles trocken.',
  hinweis: 'Die Spur spricht Vokale im Takt, Bass und Kick behalten ihren Druck. Die Folge gehört zur Spur und läuft in jedem Muster weiter.',
  regler: [
    r('throat', 'Kehle', [-12, 12, 0], 0.1, 'HT', 'Verschiebt alle Formanten: rechts klein und hell, links groß und dunkel.'),
    anteil('clarity', 'Deutlich', 0.5, 'Wie schmal die Formanten sind: links färbt es, rechts spricht es.'),
    r('glideMs', 'Gleiten', [1, 200, 12], 0.1, 'ms', 'Der Weg von Vokal zu Vokal: kurz schnappt er, lang singt er.', {log: true}),
    r('stepBeats', 'Schritt', [0.0625, 4, 0.25], 0.0625, 'Schläge', 'Wie lange ein Vokal gilt.', {taste: true, stufen: Object.freeze([[0.0625, '1/64'], [0.125, '1/32'], [1 / 6, '1/16 T'], [0.25, '1/16'], [1 / 3, '1/8 T'], [0.5, '1/8'], [0.75, '1/8.'], [1, '1/4'], [2, '1/2'], [4, '1/1']])}),
  ],
  wahlen: [folge('vowels', 'Vokale', 'Sechzehn Vokale, einer je Schritt, immer wieder von vorn.', [['aoieaoieaoieaoie', 'A O I E', 'Vier im Wechsel'], ['oaoaoaoaoaoaoaoa', 'O A', 'O und A im Wechsel'],
    ['aaaaooooaaaaiiii', 'A O A I', 'Jeder viermal'], ['aeiouaeiouaeioua', 'A E I O U', 'Alle fünf im Kreis'], ['aioeiauoeaiouiea', 'A I O E', 'Bunt gemischt']])],
  modul: {breite: 300, spalten: 4, bild: ['throat', 'clarity'], knoepfe: ['throat', 'clarity', 'glideMs', 'mix']},
  rezepte: [
    rezept('vier-vokale', 'Vier Vokale', 0.7, {...SPRECH_GRUND}),
    rezept('saeure', 'Sprechende Säure', 0.7, {...SPRECH_GRUND, vowels: 'oaoaoaoaoaoaoaoa', clarity: 0.65, glideMs: 25}),
    rezept('fraktal', 'Fraktal', 0.8, {...SPRECH_GRUND, vowels: 'aioeiauoeaiouiea', clarity: 0.7, glideMs: 3}),
    rezept('nebelchor', 'Chor im Nebel', 0.6, {...SPRECH_GRUND, vowels: 'aaaaooooaaaaiiii', throat: -2, clarity: 0.35, glideMs: 180}),
    rezept('roboter', 'Roboter', 1, {...SPRECH_GRUND, vowels: 'aeiouaeiouaeioua', throat: -5, clarity: 0.85, glideMs: 1, stepBeats: 0.5}),
    rezept('kleine-kehle', 'Kleine Kehle', 0.7, {...SPRECH_GRUND, vowels: 'aeiouaeiouaeioua', throat: 7, clarity: 0.6, glideMs: 40}),
  ],
};

// ── Klangkörper
const SAITEN_GRUND = {pitchSemis: 0, decayS: 1.2, bright: 0.6, detuneCents: 4, width: 0.5};
const KLANGKOERPER = {
  name: 'Klangkörper', bild: 'tafelsaite', nach: 'grainCloud', mix: 0.3,
  mischung: 'Bis 50 % kommen die Saiten dazu, darüber geht das Trockene zurück.',
  hinweis: 'Sechs Saiten klingen auf den Tönen eines Akkords nach, angeregt von allem über 180 Hz. Vorlagen lassen Ton und Akkord stehen.',
  regler: [
    r('pitchSemis', 'Lage', [-24, 24, 0], 1, 'HT', 'Schiebt den ganzen Akkord in Halbtönen.'),
    r('decayS', 'Nachklang', [0.05, 4, 1.2], 0.01, 's', 'Wie lange die Saiten klingen, bis sie um 60 dB gefallen sind. Nach dem Stopp ist gleich Ruhe.', {log: true}),
    anteil('bright', 'Höhen', 0.6, 'Unten dumpf wie Holz, oben hell wie Metall.'),
    r('detuneCents', 'Schwebung', [0, 30, 4], 0.1, 'Cent', 'Rückt linke und rechte Saiten auseinander: Gleiche Töne schweben.'),
    anteil('width', 'Breite', 0.5, 'Wie weit die Saiten zwischen links und rechts verteilt sind.'),
  ],
  wahlen: [wahl('root', 'Grundton', 'Der tiefste Ton des Akkords; bei Lage 0 liegt er zwischen C3 und H3.', GRUNDTOENE.map((wert, i) => [wert, tonName(i)])),
    wahl('chord', 'Akkord', 'Die Töne der sechs Saiten.', [['minor', 'Moll'], ['major', 'Dur'], ['fifth', 'Quinte', 'Grundton und Quinte'], ['octaves', 'Oktave', 'Nur Oktaven'], ['fourth', 'Quarte', 'Grundton und Quarte'], ['minor7', 'Moll 7', 'Moll mit kleiner Septime']])],
  /** Was das Stück vorgibt und keine Vorlage ändert: Grundton und Moll oder Dur aus seiner Tonart. */
  stueck: {felder: ['root', 'chord'], aus: t => ({root: GRUNDTOENE[t.grundton], chord: ['dur', 'phrygischdominant'].includes(t.leiter) ? 'major' : 'minor'})},
  modul: {breite: 336, bild: ['pitchSemis', 'decayS'], knoepfe: ['pitchSemis', 'decayS', 'bright', 'detuneCents', 'width', 'mix']},
  rezepte: [
    rezept('fahne', 'Akkordfahne', 0.3, {...SAITEN_GRUND}),
    rezept('hats', 'Klingende Hats', 0.35, {...SAITEN_GRUND, pitchSemis: 12, decayS: 0.6, bright: 0.9, detuneCents: 6, width: 0.9}),
    rezept('glas', 'Glasharfe', 0.3, {...SAITEN_GRUND, pitchSemis: 24, decayS: 2.5, bright: 0.85, detuneCents: 3, width: 1}),
    rezept('holz', 'Kurzes Holz', 0.3, {...SAITEN_GRUND, decayS: 0.15, bright: 0.25, detuneCents: 0, width: 0.3}),
    rezept('saeure', 'Säure auf Metall', 0.3, {...SAITEN_GRUND, decayS: 0.35, bright: 1, detuneCents: 2, width: 0.4}),
    rezept('kessel', 'Tiefer Kessel', 0.35, {...SAITEN_GRUND, pitchSemis: -12, decayS: 1.8, bright: 0.35, detuneCents: 8, width: 0.6}),
    rezept('uebergang', 'Langer Übergang', 0.7, {...SAITEN_GRUND, decayS: 4, detuneCents: 10, width: 1}),
  ],
};

// ── Dichte
const DICHTE_GRUND = {amount: 0.5, speed: 1, lowLift: 0, highLift: 1};
const DICHTE = {
  name: 'Dichte', bild: 'pegellinien', nach: 'compressor', mix: 1,
  mischung: 'Anteil des Gehobenen; 100 % ist die volle Dichte.',
  hinweis: 'Hebt nur das Leise, in drei Bändern; Spitzen bleiben, wo sie sind. Der Ton kommt 0,3 ms später.',
  regler: [
    anteil('amount', 'Stärke', 0.5, 'Wie weit das Leise steigt, ganz oben um bis zu 18 dB.'),
    r('speed', 'Tempo', [0.25, 4, 1], 0.01, '×', 'Wie schnell das Leise nach einem Schlag wieder hochkommt; ab 2 atmet es hörbar.', {log: true}),
    anteil('lowLift', 'Tiefen', 0, 'Wie viel davon alles unter 200 Hz bekommt; bei 0 bleiben Kick und Bass stehen.'),
    anteil('highLift', 'Höhen', 1, 'Wie viel davon alles über 2,5 kHz bekommt.'),
  ],
  wahlen: [],
  modul: {breite: 288, bild: ['speed', 'amount'], knoepfe: ['amount', 'speed', 'lowLift', 'highLift', 'mix']},
  rezepte: [
    rezept('dicht', 'Dicht', 1, {...DICHTE_GRUND}),
    rezept('hats', 'Hats nach vorn', 1, {...DICHTE_GRUND, amount: 0.7, speed: 2}),
    rezept('fahnen', 'Fahnen hoch', 1, {...DICHTE_GRUND, amount: 0.8, speed: 0.6, highLift: 0.7}),
    rezept('wand', 'Lead als Wand', 1, {...DICHTE_GRUND, amount: 1, speed: 1.5, lowLift: 0.3, highLift: 0.8}),
    rezept('chor', 'Chor ganz nah', 1, {...DICHTE_GRUND, amount: 0.6, speed: 0.5, lowLift: 0.2, highLift: 0.6}),
    rezept('atmet', 'Alles atmet', 1, {...DICHTE_GRUND, amount: 1, speed: 4, lowLift: 1}),
  ],
};

export const SPUREFFEKTE = Object.freeze({clubFilter: CLUBFILTER, tapeEcho: BANDECHO, amplifier: VERSTAERKER, frequencyShifter: FREQUENZSCHIEBER, grainCloud: KOERNERWOLKE,
  vowel: SPRECHEN, resonator: KLANGKOERPER, density: DICHTE});
export const spureffekt = art => (Object.hasOwn(SPUREFFEKTE, art) ? SPUREFFEKTE[art] : null);

/** Setzt die Spureffekte in eine Artenliste ein, jeden hinter seinen Verwandten. */
export function mitSpureffekten(arten) {
  const liste = [...arten];
  for (const [art, t] of Object.entries(SPUREFFEKTE)) { const i = liste.indexOf(t.nach); liste.splice(i < 0 ? liste.length : i + 1, 0, art); }
  return Object.freeze(liste);
}

/** Die Vorgaben eines neuen Effekts: dieselben wie in der Engine. */
export const spurVorgaben = art => {
  const t = SPUREFFEKTE[art];
  return Object.fromEntries([...t.wahlen.map(w => [w.feld, w.optionen[0].wert]), ...t.regler.map(x => [x.feld, x.vorgabe])]);
};

/** Die Parameter eines Effekts, vollständig. */
const SPAETERE = Object.fromEntries(Object.entries(SPUREFFEKTE).map(([art, t]) => [art, Object.fromEntries(t.regler.filter(x => x.spaeter).map(x => [x.feld, x.vorgabe]))]));
export const spurWerte = effekt => ({...SPAETERE[effekt?.kind], ...effekt?.parameters});

/** Die Regler in der Form von `effektParameter`: Wahlen zuerst, dann die Zahlen in der Folge der Tafel. */
const BESCHREIBUNG = new Map(Object.entries(SPUREFFEKTE).map(([art, t]) => [art, Object.freeze([
  ...t.wahlen.map(w => Object.freeze({feld: w.feld, objekt: 'parameters', typ: 'auswahl', wort: w.wort, hilfe: w.hilfe, optionen: w.optionen, fest: true, ...(w.folge && {folge: true})})),
  ...t.regler.map(x => Object.freeze({...x, objekt: 'parameters', ...(x.stufen ? {typ: 'stufen', fest: true} : x.schalter ? {typ: 'schalter'} : {})})),
])]));
export const spurBeschreibung = art => BESCHREIBUNG.get(art) ?? null;
