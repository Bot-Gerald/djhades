// Die Texte des Studios, deutsch und englisch. Die Sprache nennt die Seite (`<html lang>`).
const EN = document.documentElement.lang === 'en';
/** Wie die Spuren der Stücke auf Englisch heißen; was hier fehlt, heißt in beiden Sprachen gleich. */
const SPUREN = { 'Säurespur 2': 'Acid 2', Säure: 'Acid', 'Acid-Hymne': 'Acid anthem', Fläche: 'Pad', Zweitstimme: 'Second voice', Sog: 'Pull', Glitzer: 'Glitter', Gummibass: 'Rubber bass', Figur: 'Riff', Melodie: 'Melody', Antwort: 'Answer', Frauenchor: 'Female choir' };

export const TEXT = {
  spur: (n) => (EN ? SPUREN[n] ?? n : n),
  mikrofon: EN ? 'Microphone' : 'Mikrofon',
  keinMikrofon: EN ? 'No microphone found. Connect one and try again.' : 'Kein Mikrofon gefunden. Schließ eines an und versuch es noch einmal.',
  mikrofonNein: EN ? 'The browser did not allow the microphone.' : 'Der Browser hat das Mikrofon nicht erlaubt.',
  keinTon: (n) => (EN ? `“${n}” has no sound this browser can read.` : `In „${n}“ ist kein Ton, den dieser Browser lesen kann.`),
  laengste: (s) => (EN ? `Here, ${s} seconds is the longest.` : `Hier sind ${s} Sekunden das Längste.`),
  aufnahme: (n) => (EN ? `Recording ${n}` : `Aufnahme ${n}`),
};
