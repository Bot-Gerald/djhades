import { positionText, positionLesen, laengeText, uhrText } from './schnitt-inspektor-modell.js';
import { bereichInhalt, bereichOrdnen } from './schnitt-zeitbereich.js';
import { takteInSekunden } from './schnitt-modell.js';

// Derselbe Zeitbereich wie im Lineal; Eingaben und Taten gehen an dessen Wege.
export function baueZeitbereichInspektor(dokument, haken) {
  const wurzel = dokument.createElement('section');
  wurzel.className = 'insp-ansicht'; wurzel.id = 'insp-zeitbereich'; wurzel.hidden = true;
  wurzel.setAttribute('aria-label', 'Zeitbereich');
  const paar = dokument.createElement('div'); paar.className = 'insp-paar';
  const felder = {};
  for (const [key, wort] of [['von', 'Anfang'], ['bis', 'Ende']]) {
    const label = dokument.createElement('label'); label.className = 'insp-kachel';
    const name = dokument.createElement('small'); name.textContent = wort;
    const feld = dokument.createElement('input'); feld.type = 'text'; feld.className = 'insp-zahl';
    feld.setAttribute('aria-label', `${wort} des Zeitbereichs, Takt.Schlag.Sechzehntel`);
    feld.addEventListener('change', () => {
      const b = haken.zustand().bereich;
      const wert = positionLesen(feld.value);
      const neu = b && wert !== null ? bereichOrdnen(key === 'von' ? wert : b.von, key === 'bis' ? wert : b.bis) : null;
      if (neu) haken.rufe.bereichKanten?.(neu);
      else haken.melde('Der Zeitbereich braucht einen lesbaren Anfang und ein Ende dahinter.');
      zeige(haken.zustand());
    });
    label.append(name, feld); paar.append(label); felder[key] = feld;
  }
  const laenge = dokument.createElement('p'); laenge.className = 'insp-zaehler';
  const inhalt = dokument.createElement('p'); inhalt.className = 'insp-zaehler';
  const taten = dokument.createElement('div'); taten.className = 'insp-taten';
  for (const [ruf, wort] of [['bereichKopieren', 'Kopieren'], ['bereichLeeren', 'Leeren'], ['bereichHerausnehmen', 'Zeit herausnehmen'], ['bereichSchleife', 'Schleife'], ['bereichAufheben', 'Aufheben']]) {
    const knopf = dokument.createElement('button'); knopf.type = 'button'; knopf.className = 'insp-tat';
    knopf.textContent = wort; knopf.addEventListener('click', () => haken.rufe[ruf]?.()); taten.append(knopf);
  }
  wurzel.append(paar, laenge, inhalt, taten);
  function zeige(z) {
    const b = z.bereich;
    if (!b) return;
    for (const key of ['von', 'bis']) if (dokument.activeElement !== felder[key]) felder[key].value = positionText(b[key]);
    laenge.textContent = `${laengeText(b.bis - b.von)} Takte · ${uhrText(takteInSekunden(b.bis - b.von, z.modell))}`;
    const was = bereichInhalt(z.modell, b.von, b.bis);
    inhalt.textContent = `${was.ganz} ganze Clips · ${was.angeschnitten} angeschnitten · ${was.spuren.length} Spuren`;
  }
  return { wurzel, zeige };
}
