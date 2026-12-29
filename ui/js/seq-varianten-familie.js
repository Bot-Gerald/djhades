/** Familien gehören zur Projektdatei, nie allein zum Browsermerker. */
const copy = value => JSON.parse(JSON.stringify(value));

export function seqFamilie(project, name = project.name, revision = null) {
  return copy(project.extensions?.variantFamily ?? {
    id:project.id, root:{project:name,id:project.id,revision}, parent:null,
    kind:'variant', rating:0,
  });
}

/** Eine neue Datei erbt die Familie, aber keine fremde Bewertung oder Sperre. */
export function seqFamilienKopie(project, source, kind = 'variant') {
  if (!['variant','probe','final'].includes(kind)) throw Error('Unbekannte Variantenart.');
  const family = seqFamilie(source.projekt, source.name, source.revision);
  project.extensions ??= {};
  project.extensions.variantFamily = {...family, kind, rating:0,
    exports:[],
    parent:{project:source.name,id:source.projekt.id,revision:source.revision}};
  delete project.extensions.favoriteProtection;
  delete project.extensions.variantRatings;
  delete project.extensions.variantOf;
  return project;
}

/** Der genaue Quellstand begleitet das Ergebnis; Dateinamen sind keine Identität. */
export function seqExportMerken(project, source, result) {
  if (!result?.pfad || !source.revision) throw Error('Exportpfad oder Quellrevision fehlt.');
  project.extensions ??= {};
  const family=seqFamilie(project,source.name,source.revision);
  project.extensions.variantFamily={...family,exports:[...(family.exports??[]),{
    path:result.pfad,name:result.name,source:{project:source.name,id:source.projekt.id,
      revision:source.revision,address:source.adresse},durationS:result.dauerS,
  }]};
  return project;
}

export function seqVarianteBewerten(project, rating, kind) {
  if (!Number.isInteger(rating) || rating < 0 || rating > 5
      || !['variant','probe','final'].includes(kind)) throw Error('Bewertung 0 bis 5 und eine Variantenart wählen.');
  project.extensions ??= {};
  project.extensions.variantFamily = {...seqFamilie(project),rating,kind};
  return project;
}

export function seqMusterBewerten(project, patternId, rating) {
  if (!project.patterns.some(p=>p.id===patternId) || !Number.isInteger(rating) || rating<0 || rating>5) throw Error('Vorhandenes Muster und Bewertung 0 bis 5 wählen.');
  project.extensions ??= {};
  project.extensions.variantRatings={...project.extensions.variantRatings,[patternId]:rating};
  return project;
}

/** Auch ältere Schutzvarianten werden über ihre gespeicherte Herkunft verbunden.
 * Fehlende/zyklische Eltern bleiben sichtbar, ohne eine Familie zu erfinden. */
export function seqFamilienListe(entries) {
  const byName = new Map(entries.map(entry => [entry.name,entry]));
  function family(entry, seen = new Set()) {
    if (entry.project.extensions?.variantFamily) return seqFamilie(entry.project,entry.name,entry.revision);
    const source = entry.project.extensions?.variantOf?.project
      ?? entry.project.extensions?.seqVersion?.quelle?.projekt;
    if (source && byName.has(source) && !seen.has(source)) {
      seen.add(entry.name);
      return {...family(byName.get(source),seen), rating:0, kind:'variant',
        parent:{project:source,revision:entry.project.extensions?.variantOf?.revision??null}};
    }
    return seqFamilie(entry.project,entry.name,entry.revision);
  }
  return entries.map(entry => ({...entry,family:family(entry)})).sort((a,b) =>
    b.family.rating-a.family.rating || a.name.localeCompare(b.name,'de'));
}
