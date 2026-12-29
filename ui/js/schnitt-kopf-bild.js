// Wo der Abspielkopf des Schnitts in diesem Bild steht.
//
// Die Engine meldet seine Stelle zehnmal je Sekunde.

/** Ab dieser Abweichung ist es ein Sprung und kein ungenauer Bericht. */
const SPRUNG_S = 0.12;
/** So schnell verschwindet eine kleine Abweichung (Zeitkonstante). */
const GLEITEN_MS = 150;
/** So lange läuft er ohne neuen Bericht weiter; danach wartet er auf die Engine. */
const OHNE_BERICHT_MS = 400;

export function erstelleKopfBild() {
  let an = false, stelle = 0, zuletzt = 0, sek = 0, seit = 0, schleife = null;
  const falte = (s) => (schleife && s >= schleife.bis ? schleife.von + (s - schleife.von) % (schleife.bis - schleife.von) : s);
  return {
    /** Ein Bericht: die Stelle, seine Ankunft und die Schleife `{ von, bis }` oder `null`. Steht der Kopf schon dahinter, läuft er weiter. */
    melde(sekunden, jetzt, sl = null) {
      sek = sekunden; seit = jetzt;
      schleife = sl && sl.bis > sl.von && sekunden < sl.bis ? sl : null;
      if (!an) { an = true; stelle = sekunden; zuletzt = jetzt; }
    },
    /** Er steht. Der nächste Bericht beginnt neu. */
    halt() { an = false; },
    /** Die Stelle in diesem Bild. */
    lies(jetzt) {
      const dt = Math.max(0, jetzt - zuletzt);
      zuletzt = jetzt;
      if (!an || jetzt - seit > OHNE_BERICHT_MS) return stelle;
      const soll = falte(sek + Math.max(0, jetzt - seit) / 1000);
      stelle = falte(stelle + dt / 1000);
      let ab = soll - stelle;
      if (schleife && Math.abs(ab) > (schleife.bis - schleife.von) / 2) ab -= Math.sign(ab) * (schleife.bis - schleife.von);
      stelle = Math.abs(ab) > SPRUNG_S ? soll : falte(stelle + ab * (1 - Math.exp(-dt / GLEITEN_MS)));
      return stelle;
    },
  };
}
