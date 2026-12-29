/** Übungskopie: erst kanonisch ablegen, dann den bestehenden Wechselweg benutzen. */
export function uebungsName(basis, art, namen) {
  const ende = art === 'uebergang' ? ' Uebung Uebergang' : ' Uebung Schnitt';
  const da = new Set(namen.map(n => String(n).toLocaleLowerCase('de')));
  for (let i = 1; i < 1000; i++) {
    const zusatz = ende + (i > 1 ? ' ' + i : '');
    const name = String(basis).slice(0, 64 - zusatz.length).trimEnd() + zusatz;
    if (!da.has(name.toLocaleLowerCase('de'))) return name;
  }
  throw new Error('Zu viele gleichnamige Übungskopien. Bitte einen anderen Projektnamen verwenden.');
}
export function uebungsStandGleich(a, b) {
  return !!a && !!b && a.name === b.name && a.revision === b.revision && a.nr === b.nr && a.absicht === b.absicht && !b.ungesichert && !b.rolleUngesichert;
}
export async function erstelleUebung(art, { stand, sichern, lesen, namen, schreiben, oeffnen }) {
  if (!['schnitt', 'uebergang'].includes(art)) return { ok: false, grund: 'Unbekannte Übung.' };
  const vor = stand();
  if (!vor.name) return { ok: false, grund: 'Das Ausgangsprojekt zuerst unter einem Namen sichern. Danach entsteht eine eigene Übungskopie.' };
  if (vor.rolleUngesichert) return { ok: false, grund: 'Die offenen Noten zuerst im Projekt sichern.' };
  let kopie = null;
  try {
    if (vor.ungesichert) await sichern();
    const basis = stand();
    if (basis.name !== vor.name || basis.absicht !== vor.absicht || basis.ungesichert || basis.rolleUngesichert || !basis.revision || basis.revision === 'neu') {
      return { ok: false, grund: 'Das Ausgangsprojekt ist noch nicht sicher abgelegt oder wurde gewechselt. Die Übung wurde nicht begonnen.' };
    }
    const original = await lesen(basis.name);
    if (!uebungsStandGleich(basis, stand()) || original.revision !== basis.revision) {
      return { ok: false, grund: 'Der Projektstand hat sich geändert. Die Übung wurde nicht begonnen; die offene Arbeit bleibt.' };
    }
    const neueNamen = await namen();
    if (!uebungsStandGleich(basis, stand())) return { ok: false, grund: 'Während der Vorbereitung wurde weitergearbeitet. Bitte die Kopie erneut anlegen.' };
    const name = uebungsName(basis.name, art, neueNamen);
    const revision = await schreiben(name, original.inhalt, 'neu');
    kopie = name;
    if (!revision) return { ok: false, kopie, grund: 'Die Kopie wurde möglicherweise geschrieben, aber ihre Revision fehlt. Die offene Arbeit bleibt.' };
    if (!uebungsStandGleich(basis, stand())) return { ok: false, kopie, grund: 'Die Kopie ist abgelegt; inzwischen wurde weitergearbeitet. Sie wurde nicht geöffnet.' };
    if (!await oeffnen(name, basis)) return { ok: false, kopie, grund: 'Die Kopie ist abgelegt, konnte aber nicht sicher geöffnet werden. Die Übung wurde nicht begonnen.' };
    return { ok: true, kopie, ursprung: basis.name, art };
  } catch (e) {
    return { ok: false, kopie, grund: 'Übung nicht begonnen: ' + e.message + (kopie ? ' Die bereits abgelegte Kopie bleibt in der Projektliste.' : '') };
  }
}
