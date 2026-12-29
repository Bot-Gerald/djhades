// Kurze Namen der Schläge, wo der ganze nicht passt: auf der Taste am Gerät, in der Instrumentspalte der Noten, im Schwung.
// Eine Liste für alle drei, damit derselbe Schlag überall gleich heißt.
const KURZ = Object.freeze([['Hat geschlossen', 'Hat zu'], [' gedämpft', ' zu'], ['Klanghölzer', 'Hölzer'], ['Rahmentrommel', 'Rahmen'],
  ['Kistentrommel', 'Kiste'], ['Bremstrommel', 'Brems'], ['Schlitztrommel', 'Schlitz'], ['Schlittenschellen', 'Schlitten']]);
export const schlagWort = (name) => KURZ.reduce((n, [lang, kurz]) => n.replace(lang, kurz), String(name ?? ''));
