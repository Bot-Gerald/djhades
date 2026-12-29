/**
 * Köpfe und Clipgriffe bei Zoom und Spur-Stumm/Solo erhalten. Nur die beiden
 * Spurschalter dürfen sich im Modell unterscheiden. Jede andere Änderung verlangt
 * den vollen Neubau samt frischen Gesten.
 */
function bildSchluessel(modell) {
  return JSON.stringify({
    ...modell,
    spuren: modell.spuren.map(({ stumm, solo, ...spur }) => spur),
  });
}

export class SpurenDom {
  #stand = null;
  /**
   * Der Schlüssel, den ein ABGELEHNTES `aktualisieren` gerade gerechnet hat: Im
   * selben Zug folgen Neubau und `merken` für dasselbe Modell, und dort wird er
   * übernommen, statt das ganze Modell ein zweites Mal zu serialisieren. Für ein
   * anderes Modellobjekt gilt er nicht. Zoom- und Rollende ohne Modelländerung
   * serialisieren weiter einmal: Das erkennt auch Änderungen am selben Objekt.
   */
  #abgelehnt = null;

  merken(modell, element) {
    const zeilen = [...element.querySelectorAll('.schnitt-spur')];
    const schluessel = this.#abgelehnt?.modell === modell ? this.#abgelehnt.schluessel : bildSchluessel(modell);
    this.#abgelehnt = null;
    this.#stand = {
      schluessel,
      element,
      zeilen: zeilen.map(zeile => ({
        zeile,
        stumm: zeile.querySelector('.schnitt-ms-stumm'),
        solo: zeile.querySelector('.schnitt-ms-solo'),
      })),
    };
  }

  aktualisieren(modell, element, hoerbar) {
    const stand = this.#stand;
    this.#abgelehnt = null;
    const schluessel = stand ? bildSchluessel(modell) : null;
    if (!stand || stand.element !== element || stand.schluessel !== schluessel
        || stand.zeilen.length !== modell.spuren.length
        || stand.zeilen.some(({ zeile, stumm, solo }, i) => !element.contains(zeile)
          || zeile.dataset.spur !== String(i) || !stumm || !solo)) {
      if (schluessel !== null) this.#abgelehnt = { modell, schluessel };
      return false;
    }
    for (const [i, { zeile, stumm, solo }] of stand.zeilen.entries()) {
      zeile.dataset.hoerbar = String(hoerbar(modell, i));
      stumm.setAttribute('aria-pressed', String(modell.spuren[i].stumm));
      solo.setAttribute('aria-pressed', String(modell.spuren[i].solo));
    }
    return true;
  }
}
