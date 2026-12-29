// Reine Entscheidungen der Sync-Oberflaeche. Kein DOM, keine Engine.

/**
 * Gibt den bestaetigten Pitch zur Uebernahme frei.
 *
 * Der Status ist die Wahrheit und darf deshalb bei jedem Bericht
 * nachgezogen werden. Nur waehrend eine Hand oder Taste den Pitchregler
 * wirklich bedient, bleibt der lokale Wert stehen.
 *
 * @param {number|null|undefined} gemeldet
 * @param {boolean} inBedienung
 * @returns {number|undefined}
 */
export function pitchAusStatus(gemeldet, inBedienung) {
  if (inBedienung || !Number.isFinite(gemeldet)) return undefined;
  return gemeldet;
}

/**
 * Welche Sync-Bedienelemente im aktuellen Zustand wirklich etwas tun koennen.
 *
 * Tempo braucht beide Beatgrids; Phase zusaetzlich zwei laufende Abspielkoepfe.
 *
 * @param {{
 * bedienbar: boolean,
 * hatTrack: boolean,
 * hatRaster: boolean,
 * laeuft: boolean,
 * istMaster: boolean,
 * wirdGehalten: boolean,
 * hatAnderenMaster: boolean,
 * andererMasterHatRaster: boolean,
 * andererMasterLaeuft: boolean,
 * }} stand
 */
export function syncBedienbarkeit(stand) {
  const deckBereit = stand.bedienbar && stand.hatTrack && stand.hatRaster;
  const zielBereit =
    deckBereit &&
    !stand.istMaster &&
    stand.hatAnderenMaster &&
    stand.andererMasterHatRaster;

  return {
    master: stand.bedienbar && (stand.istMaster || (stand.hatTrack && stand.hatRaster)),
    tempo: zielBereit,
    // Tempo kann vor dem Start feststehen. Eine Phase gibt es dagegen erst,
    // wenn beide Abspielkoepfe wirklich laufen.
    phase: zielBereit && stand.laeuft && stand.andererMasterLaeuft,
    dauer: stand.bedienbar && (stand.wirdGehalten || zielBereit),
  };
}

/**
 * Erklaert den ersten fehlenden Baustein einer Sync-Beziehung.
 *
 * Der Satz steht sichtbar unter den Knöpfen und kann dieselben Knöpfe als
 * zugaengliche Beschreibung begleiten. Leere Zeichenfolge heisst: Es fehlt
 * nichts, das hier erklaert werden muesste.
 *
 * @param {{
 *   bedienbar: boolean,
 *   hatTrack: boolean,
 *   hatRaster: boolean,
 *   laeuft: boolean,
 *   istMaster: boolean,
 *   hatAnderenMaster: boolean,
 *   andererMasterHatRaster: boolean,
 *   andererMasterLaeuft: boolean,
 * }} stand
 * @returns {string}
 */
export function syncHinweis(stand) {
  if (!stand.bedienbar) return '';
  if (!stand.hatTrack) return 'Für Sync zuerst einen Track laden.';
  if (!stand.hatRaster) return 'Tempo unbekannt: BPM-Anzeige öffnen und Tempo eingeben oder tappen.';
  if (stand.istMaster) return '';
  if (!stand.hatAnderenMaster) {
    return 'Für Sync zuerst ein anderes Deck als „Führt“ wählen.';
  }
  if (!stand.andererMasterHatRaster) {
    return 'Tempo des führenden Decks unbekannt: Dort die BPM-Anzeige öffnen.';
  }
  if (!stand.laeuft && !stand.andererMasterLaeuft) {
    return 'Phase pausiert: Dieses und das führende Deck müssen laufen. Tempo und Halten bleiben verfügbar.';
  }
  if (!stand.laeuft) {
    return 'Phase pausiert: Dieses Deck muss laufen. Tempo und Halten bleiben verfügbar.';
  }
  if (!stand.andererMasterLaeuft) {
    return 'Phase pausiert: Das führende Deck muss laufen. Tempo und Halten bleiben verfügbar.';
  }
  return '';
}
