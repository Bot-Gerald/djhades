/** Schutzbedingungen des bestätigten FX-Reloads, vor und nach dem Wechsel getrennt. */
export function fxStandVorNeuladenGilt(basis, lokal, putRevision, frischRevision, ungesichert = false, konflikt = false) {
  return Boolean(basis?.name && basis?.revision && basis.nr === lokal?.nr && lokal?.name === basis.name
    && lokal.revision === basis.revision && putRevision && frischRevision === putRevision
    && !ungesichert && !konflikt);
}

export function fxStandNachNeuladenGilt(basis, lokal, putRevision, ungesichert = false, konflikt = false) {
  return Boolean(basis?.name && basis?.revision && basis.nr === lokal?.nr && lokal?.name === basis.name
    && lokal.revision === putRevision && putRevision && !ungesichert && !konflikt);
}
