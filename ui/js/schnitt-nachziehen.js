// Ein fester Sammeltermin; fortlaufende Handereignisse verschieben ihn nicht.
// Der Besitzer kommt aus der wirklichen Flaeche/Verbindung, niemals aus Timerdaten.
export function nachziehenPlan({ stand, besitzer, hinaus, setzen = setTimeout, loeschen = clearTimeout }) {
  let generation = 0, geplant = null;
  function verwerfen() {
    generation++;
    if (stand.nachzieher !== 0) loeschen(stand.nachzieher);
    stand.nachzieher = 0;
    geplant = null;
  }
  function anfordern() {
    const jetzt = besitzer();
    if (jetzt === null) { verwerfen(); return; }
    if (stand.nachzieher !== 0) {
      if (geplant === jetzt) return;
      verwerfen();
    }
    geplant = jetzt;
    const eigeneGeneration = generation;
    const kennung = setzen(() => {
      if (generation !== eigeneGeneration || stand.nachzieher !== kennung) return;
      // Ein reentranter Klangwechsel muss seinen eigenen naechsten Termin erhalten.
      stand.nachzieher = 0;
      geplant = null;
      if (besitzer() !== jetzt) return;
      hinaus();
    }, 80);
    stand.nachzieher = kennung;
  }
  return { anfordern, verwerfen };
}
