/** Das Ziel einer Abschnittsaktion. Mehrdeutige Treffer werden niemals geraten. */
export function abschnittAnStelle(gruppen, stelle, spur = null) {
  const liste = Array.isArray(gruppen) ? gruppen : [];
  if (stelle === null) return liste.length === 1 ? liste[0] : null;
  if (!Number.isFinite(stelle)) return null;
  const treffer = liste.filter((g) => (spur === null || g.spur === spur)
    && stelle >= g.startTakt && stelle < g.startTakt + g.laengeTakte);
  return treffer.length === 1 ? treffer[0] : null;
}
