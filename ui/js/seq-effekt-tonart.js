/**
 * Ton und Akkord eines Effekts, der auf Tönen des Stücks klingt: zwei Listen neben seinem Namen, und solange er nicht auf
 * der Tonart des Stücks steht, eine Taste, die ihn dorthin holt. Was gilt, sagt `tonart.js` für alle Werkzeuge.
 */
import { stelleWahl } from './leichte-anzeige.js';
import { spureffekt } from './spureffekte.js';
import { symbol } from './symbole.js';
import { geltendeTonart, tonName, tonartName } from './tonart.js';

/** Was das Stück einem Effekt dieser Art vorgibt, oder null: keine Tonart bekannt, oder die Art hat damit nichts zu tun. */
export function ausDemStueck(art, projekt) {
  const s = spureffekt(art)?.stueck, t = s && geltendeTonart(projekt);
  return t ? s.aus(t) : null;
}

/** Baut die Listen hinter `nach`; `setze` bekommt die geänderten Felder. Gibt zurück, was sie auf einen Effekt stellt. */
export function tonwahl({art, nach, projekt, setze}) {
  const kasten = document.createElement('span'), hole = document.createElement('button');
  kasten.className = 'fk-ton'; hole.className = 'mx-taste'; hole.type = 'button'; hole.append(symbol('noten', 13));
  const listen = spureffekt(art).wahlen.map(w => {
    const liste = document.createElement('select'); liste.className = 'fk-quelle'; liste.title = `${w.wort}: ${w.hilfe}`; liste.setAttribute('aria-label', w.wort);
    liste.append(...w.optionen.map(o => new Option(o.kurz, o.wert)));
    liste.addEventListener('change', () => setze({[w.feld]: liste.value}));
    return {w, liste};
  });
  hole.addEventListener('click', () => { const neu = ausDemStueck(art, projekt()); if (neu) setze(neu); });
  kasten.append(...listen.map(l => l.liste), hole); nach.after(kasten);
  let schrift = null;
  return e => {
    const t = geltendeTonart(projekt()), neu = ausDemStueck(art, projekt()), marke = t ? `${t.grundton} ${t.leiter}` : '';
    // Die Töne heißen wie in dieser Tonart: B in d-Moll, Ais in H-Dur.
    if (marke !== schrift) { schrift = marke; for (const {w, liste} of listen) if (w.feld === 'root') [...liste.options].forEach((o, i) => { o.text = tonName(i, t); }); }
    for (const {w, liste} of listen) stelleWahl(liste, e.parameters[w.feld]);
    hole.hidden = !neu || Object.entries(neu).every(([feld, wert]) => e.parameters[feld] === wert);
    if (!hole.hidden) { const satz = `Ton und Akkord aus der Tonart des Stücks: ${tonartName(t)}`; hole.title = satz; hole.setAttribute('aria-label', satz); }
  };
}
