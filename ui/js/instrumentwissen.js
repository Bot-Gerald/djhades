/** Parameterwissen aus seqPresets; keine zweite Klangtabelle. */
let catalog = new Map();
let version = 0;

export function setInstrumentCatalog(instruments, controls) {
  if (!Array.isArray(instruments) || !instruments.length) return false;
  const next = new Map();
  for (const instrument of instruments) {
    if (typeof instrument?.klang !== 'string' || !Array.isArray(instrument.parameter)) return false;
    for (const p of instrument.parameter) {
      if (typeof p.param !== 'string' || !Number.isInteger(p.platz) || p.platz < 0
        || ![p.min, p.max, p.normalwert].every(Number.isFinite) || p.min >= p.max
        || typeof p.einheit !== 'string' || typeof p.wirkung !== 'string') return false;
    }
    next.set(instrument.klang, instrument);
  }
  catalog = next;
  for (const [kind, instrument] of catalog) {
    controls[kind] = instrument.parameter.map(p => ({...p, wert:p.param, vorgabe:p.normalwert}));
  }
  version++;
  return true;
}

export const instrumentCatalogVersion = () => version;
export const instrumentDescription = kind => catalog.get(kind) ?? null;

export function soundControlLabel(control) {
  return `${control.name}${control.einheit ? ` (${control.einheit})` : ''}`;
}

export function formatParameterValue(control, value) {
  if (!Number.isFinite(value)) return 'unbekannt';
  const unit = control?.einheit ?? '';
  if (unit === 'Anteil') return `${Math.round(value * 100)} %`;
  if (unit === 'Anzahl') return String(Math.round(value));
  if (unit === 'Index') return value.toFixed(2).replace('.', ',');
  if (unit === 'Faktor' || unit === '×') return `× ${value.toFixed(2).replace('.', ',')}`;
  const number = value.toFixed(2).replace('.', ',');
  return `${unit === 'HT' && value > 0 ? '+' : ''}${number}${unit ? ` ${unit}` : ''}`;
}

const different = (a,b) => !Number.isFinite(a) || Math.abs(a-b) > 0.00001 * Math.max(1, Math.abs(a), Math.abs(b));

/** Zielwerte kommen kanonisiert aus der Engine, nie aus gerundeten Makros. */
export function presetChanges(preset, {kind, values, gainDb, hasSample = false}) {
  const target = instrumentDescription(preset?.klang);
  if (!target || !Array.isArray(preset?.parameter)) return null;
  const changes = [];
  if (kind !== preset.klang) changes.push(`Instrument: ${kind} → ${preset.klang}`);
  for (const p of target.parameter) {
    const after = preset.parameter.find(v => v.param === p.param)?.wert;
    if (!Number.isFinite(after)) return null;
    const before = values?.[p.platz];
    if (kind !== preset.klang || different(before, after)) {
      changes.push(`${p.name}: ${formatParameterValue(p,before)} → ${formatParameterValue(p,after)}`);
    }
  }
  if (!Number.isFinite(preset.ausgangspegelDb)) return null;
  if (different(gainDb, preset.ausgangspegelDb)) {
    changes.push(`Pegel: ${formatParameterValue({einheit:'dB'},gainDb)} → ${formatParameterValue({einheit:'dB'},preset.ausgangspegelDb)}`);
  }
  if (hasSample) changes.push('Das geladene Sample behält Vorrang; Synthregler werden erst ohne Sample hörbar.');
  return changes;
}

/** Eine Presetkennung allein bestätigt weder die Klangwerte noch den Pegel. */
export function presetMatchesState(preset, {kind, values, gainDb}) {
  const target = instrumentDescription(preset?.klang);
  return Boolean(target && kind === preset.klang && Array.isArray(preset.parameter)
    && Number.isFinite(gainDb) && !different(gainDb,preset.ausgangspegelDb)
    && target.parameter.every(p => {
      const after = preset.parameter.find(v => v.param === p.param)?.wert;
      return Number.isFinite(after) && !different(values?.[p.platz],after);
    }));
}

/** Bedingungen für bekannte neutrale Parameterstellungen sichtbar erklären. */
export function inactiveParameterReason(kind, param, values) {
  const condition = instrumentDescription(kind)?.parameter.find(p => p.param === param)?.wirksamWenn;
  if (condition && Number.isFinite(values?.[condition.platz])
    && Math.abs(values[condition.platz] - condition.ungleich) < 1e-6) return condition.grund;
  return '';
}
