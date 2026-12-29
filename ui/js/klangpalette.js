// Klangvorlagen sind Parametersaetze mit einer stabilen Kennung.
//
// Die Liste unten gilt, solange die Engine keine eigene genannt hat.
import { KLANGARTEN, KLANG_REGLER, seqKlang, seqPreset } from './protocol.js';
import { setInstrumentCatalog, formatParameterValue, presetChanges, presetMatchesState } from './instrumentwissen.js';

function preset(id, name, family, kind, parameters) {
  return Object.freeze({ id, name, family, kind, parameters: Object.freeze(parameters) });
}

export const SOUND_PRESETS = Object.freeze([
  preset('kick-kurz', 'Kick kurz', 'Drums · Kick', 'kick', { ton: 0, dauer: 0.5, druck: 0.1 }),
  preset('kick-tief', 'Kick tief', 'Drums · Kick', 'kick', { ton: -5, dauer: 1.6, druck: 0.25 }),
  preset('kick-hart', 'Hard Kick', 'Drums · Kick', 'kick', { ton: -2, dauer: 0.85, druck: 0.85 }),
  preset('snare-kurz', 'Snare kurz', 'Drums · Snare', 'snare', { ton: 2, dauer: 0.55, druck: 0.2 }),
  preset('snare-hart', 'Snare hart', 'Drums · Snare', 'snare', { ton: -1, dauer: 1.3, druck: 0.75 }),
  preset('hat-geschlossen', 'Hat geschlossen', 'Drums · HiHat', 'hihat', { ton: 2, dauer: 0.3, druck: 0 }),
  preset('hat-lang', 'Hat lang', 'Drums · HiHat', 'hihat', { ton: -2, dauer: 3.5, druck: 0.2 }),
  preset('clap-trocken', 'Clap trocken', 'Drums · Clap', 'clap', { ton: 1, dauer: 0.6, druck: 0.4 }),
  preset('clap-hart', 'Clap hart', 'Drums · Clap', 'clap', { ton: -2, dauer: 1.4, druck: 0.7 }),
  preset('tom-tief', 'Tom tief', 'Percussion · Tom', 'tom', { ton: -7, dauer: 1.8, druck: 0.2 }),
  preset('tom-kurz', 'Tom kurz', 'Percussion · Tom', 'tom', { ton: 4, dauer: 0.5, druck: 0.45 }),
  preset('rim-hell', 'Rim hell', 'Percussion · Rim', 'rim', { ton: 7, dauer: 0.55, druck: 0.15 }),
  preset('rim-tief', 'Rim tief', 'Percussion · Rim', 'rim', { ton: -6, dauer: 1.6, druck: 0.55 }),
  preset('cowbell-kurz', 'Cowbell kurz', 'Percussion · Cowbell', 'cowbell', { ton: 3, dauer: 0.5, druck: 0.15 }),
  preset('cowbell-tief', 'Cowbell tief', 'Percussion · Cowbell', 'cowbell', { ton: -7, dauer: 1.8, druck: 0.5 }),
  preset('metalhat-kurz', 'Metal Hat kurz', 'Percussion · Metall', 'metalhat', { ton: 4, dauer: 0.4, druck: 0.2 }),
  preset('metalhat-lang', 'Metal Hat lang', 'Percussion · Metall', 'metalhat', { ton: -4, dauer: 2.5, druck: 0.55 }),
  preset('noise-kurz', 'Noise kurz', 'FX · Rauschen', 'noise', { ton: 4, dauer: 0.3, druck: 0.25 }),
  preset('noise-lang', 'Noise lang', 'FX · Rauschen', 'noise', { ton: -5, dauer: 3.5, druck: 0.65 }),
  preset('bass-trocken', 'Bass trocken', 'Bass · Sägezahn', 'bass', { dauer: 0.4, druck: 0.1 }),
  preset('bass-druck', 'Bass mit Druck', 'Bass · Sägezahn', 'bass', { dauer: 1.4, druck: 0.7 }),
  preset('sub-kurz', 'Sub kurz', 'Bass · Sub', 'sub', { tiefe: 0.25, oktave: 0 }),
  preset('sub-rund', 'Sub rund', 'Bass · Sub', 'sub', { tiefe: 0.55, oktave: 0.1 }),
  preset('sub-oktave', 'Sub + Oktave', 'Bass · Sub', 'sub', { tiefe: 0.4, oktave: 0.65 }),
  preset('acid-kurz', 'Acid kurz', 'Bass · Acid', 'acid', { hoehe: 5.5, abfall: 0.08, guete: 4 }),
  preset('acid-scharf', 'Acid scharf', 'Bass · Acid', 'acid', { hoehe: 8, abfall: 0.16, guete: 7 }),
  preset('acid-dunkel', 'Acid dunkel', 'Bass · Acid', 'acid', { hoehe: 1.5, abfall: 0.45, guete: 2.5 }),
  preset('acid-lang', 'Acid lang', 'Bass · Acid', 'acid', { hoehe: 6, abfall: 0.75, guete: 5 }),
  preset('fm-metall', 'FM Metall', 'Stabs · FM', 'epiano', { verhaeltnis: 3, anschlag: 9, abklingen: 0.08 }),
  preset('fm-stab', 'FM Stab', 'Stabs · FM', 'epiano', { verhaeltnis: 2, anschlag: 6, abklingen: 0.04 }),
  preset('fm-glocke', 'FM Glocke', 'Stabs · FM', 'epiano', { verhaeltnis: 2 / 3, anschlag: 3, abklingen: 0.35 }),
  preset('pad-eng', 'Pad eng', 'Flächen · Pad', 'pad', { stimmen: 3, spreizung: 0.12, ausklang: 0.65 }),
  preset('pad-verstimmt', 'Pad verstimmt', 'Flächen · Pad', 'pad', { stimmen: 7, spreizung: 0.8, ausklang: 1.8 }),
  preset('lead-kurz', 'Lead kurz', 'Leads · Sägezahn', 'lead', { stimmen: 3, spreizung: 0.15, ausklang: 0.07 }),
  preset('lead-rau', 'Lead rau', 'Leads · Sägezahn', 'lead', { stimmen: 7, spreizung: 0.65, ausklang: 0.18 }),
  preset('lead-verstimmt', 'Lead verstimmt', 'Leads · Sägezahn', 'lead', { stimmen: 7, spreizung: 0.9, ausklang: 0.5 }),
  preset('pluck-kurz', 'Pluck kurz', 'Stabs · Saite', 'pluck', { daempfung: 0.25, haerte: 0.8 }),
  preset('pluck-dunkel', 'Pluck dunkel', 'Stabs · Saite', 'pluck', { daempfung: 0.65, haerte: 0.15 }),
  preset('pluck-hell', 'Pluck hell', 'Stabs · Saite', 'pluck', { daempfung: 2.4, haerte: 1 }),
]);

const presetsById = new Map(SOUND_PRESETS.map((p) => [`preset:${p.id}`, p]));
const presetsByKind = new Map();
const presetFamilies = new Map();
for (const p of SOUND_PRESETS) {
  if (!presetsByKind.has(p.kind)) presetsByKind.set(p.kind, []);
  presetsByKind.get(p.kind).push(p);
  if (!presetFamilies.has(p.family)) presetFamilies.set(p.family, []);
  presetFamilies.get(p.family).push(p);
}

// Dieselben Grundwerte wie KlangParam::vorgabe, fuer Grundklang und Erkennung.
const DEFAULT_VALUES = [0.35, 0, 4, 0.2, 4, 1, 4, 0.12, 7, 0.4, 0.5, 1.5, 0.5, 0, 1, 0];

function sameValue(a, b) {
  return Number.isFinite(a) && Number.isFinite(b)
    && Math.abs(a - b) <= 0.00001 * Math.max(1, Math.abs(a));
}

/** Vergleicht die bestaetigten Werte, einschliesslich f32-Rundungsresten. */
export function presetFromState(kind, values) {
  if (!Array.isArray(values)) return null;
  const controls = KLANG_REGLER[kind] ?? [];
  return (presetsByKind.get(kind) ?? []).find((p) => controls.length > 0
    && controls.every((r) => {
      const expected = p.parameters[r.wert];
      const actual = values[r.platz];
      return sameValue(expected, actual);
    })) ?? null;
}

/** Instrument und alle sichtbaren Regler als ein atomarer Befehl. */
export function soundCommands(choice, voice, nextId) {
  const p = presetsById.get(choice);
  const kind = p?.kind ?? choice;
  if (!KLANGARTEN.some((k) => k.wert === kind)) return [];
  const values = (KLANG_REGLER[kind] ?? []).map((r) => ({
    param: r.wert,
    wert: p ? p.parameters[r.wert] : DEFAULT_VALUES[r.platz],
  }));
  return [seqKlang(nextId(), voice, kind, values)];
}

/**
 * Die Tafel der Engine, sobald `seqPresets` geantwortet hat.
 *
 * `null`, solange nichts da ist — dann gilt die eingebaute Liste oben. Ein
 * Eintrag: `{ id, name, gruppe, klang, makros, makroZiele, ausgangspegelDb }`.
 */
let enginePalette = null;

/**
 * Merkt sich die Antwort der Engine.
 *
 * Geprueft und nicht geglaubt: Ein Eintrag ohne Kennung, ohne Namen oder mit
 * einer Klangart, die diese Oberflaeche nicht kennt, faellt heraus. Eine ganz
 * leere Antwort aendert nichts.
 */
export function setEnginePalette(eintraege, instrumente) {
  if (!Array.isArray(eintraege) || eintraege.length === 0) return false;
  const gueltig = eintraege.filter((p) => typeof p?.id === 'string'
    && typeof p?.name === 'string'
    && KLANGARTEN.some((k) => k.wert === p.klang));
  if (gueltig.length === 0) return false;
  setInstrumentCatalog(instrumente, KLANG_REGLER);
  enginePalette = gueltig;
  return true;
}

/** Die gemerkte Tafel — leer, solange keine da ist. */
export function getEnginePalette() {
  return enginePalette ?? [];
}

/**
 * Der Befehl fuer einen Eintrag der ENGINE-Tafel.
 *
 * Ein einziger Befehl und keine Kette: `seqPreset` setzt Klang, Regler und
 * Ausgangspegel zusammen — die Engine ordnet das intern in einen
 * `KlangSatz` und einen Stimmenpegel, und der Spiegel traegt danach die
 * Kennung. Wer stattdessen `seqKlang` schickte, bekaeme denselben Klang
 * ohne Namen darueber.
 */
export function presetCommand(id, voice, nextId, makros) {
  return seqPreset(nextId(), voice, id, makros);
}

function atomicSoundTarget(command) {
  if (command?.type !== 'seqKlang' || !Array.isArray(command.werte)
    || !Number.isFinite(command.id)) return null;
  const named = ['kick', 'snare', 'hihat', 'bass'].indexOf(command.stimme);
  const voice = named >= 0 ? named : Number(command.stimme);
  return JSON.stringify([command.seqDeck ?? null, voice]);
}

/** Ein bereits geplanter Retry muss beim Ausfuehren noch die neueste Wahl sein. */
export class SoundRetryGuard {
  constructor() { this.latest = new Map(); }

  remember(command) {
    const target = atomicSoundTarget(command);
    if (target !== null) this.latest.set(target, command.id);
  }

  shouldRetry(command) {
    const target = atomicSoundTarget(command);
    return target === null || this.latest.get(target) === command.id;
  }
}

export function formatSoundValue(control, value) {
  return formatParameterValue(control, value);
}

/** Ein natives Feld, keine zusaetzliche Bedienreihe und kein gespeicherter UI-Klang. */
export class SoundPicker {
  constructor({ voice, number, defaultKind, send, nextId, chooseSample }) {
    this.kind = defaultKind;
    this.choice = defaultKind;
    this.editing = false;
    this.hasSample = false;
    this.number = number;
    this.lastState = null;
    this.pendingPreset = null;
    this.notice = document.createElement('p');
    this.notice.className = 'seq-preset-aenderung';
    this.notice.setAttribute('role', 'status');
    this.noticeTimer = 0;
    const field = document.createElement('select');
    this.element = field;
    field.className = 'seq-klang';
    field.disabled = true;
    field.dataset.stimme = voice;
    field.dataset.rolle = 'seq-klang';
    field.dataset.klang = defaultKind;
    field.setAttribute('aria-label', `Klang und Preset der Stimme ${number + 1}`);

    this.custom = new Option('Eigene Einstellung', 'eigen');
    this.custom.disabled = true;
    field.append(this.custom);
    // Die eingebaute Liste — sie steht sofort da, auch ohne Verbindung.
    // `applyPalette` ersetzt sie, sobald die Engine geantwortet hat.
    this.presetGruppen = [];
    for (const [family, presets] of presetFamilies) {
      const group = document.createElement('optgroup');
      group.label = family;
      for (const p of presets) group.append(new Option(p.name, `preset:${p.id}`));
      field.append(group);
      this.presetGruppen.push(group);
    }
    const basic = document.createElement('optgroup');
    this.basisGruppe = basic;
    basic.label = 'Instrumente · Grundklang';
    for (const k of KLANGARTEN.filter((k) => k.wert !== 'stumm')) {
      basic.append(new Option(k.name, k.wert, k.wert === defaultKind, k.wert === defaultKind));
    }
    field.append(basic);
    const other = document.createElement('optgroup');
    other.label = 'Sample / ohne Synthklang';
    other.append(new Option('Sample wählen …', 'sample'));
    other.append(new Option('stumm', 'stumm', defaultKind === 'stumm', defaultKind === 'stumm'));
    field.append(other);
    field.value = defaultKind;

    field.addEventListener('pointerdown', () => { this.editing = true; });
    field.addEventListener('keydown', (event) => {
      this.editing = event.key !== 'Escape' && event.key !== 'Tab';
    });
    field.addEventListener('blur', () => { this.editing = false; });
    field.addEventListener('change', () => {
      const choice = field.value;
      this.editing = false;
      // Erst ein bestaetigter Status darf die Beschriftung umstellen.
      field.value = this.choice;
      if (choice === 'sample') {
        chooseSample();
        return;
      }
      // Kennt die Engine dieses Preset, geht ein `seqPreset` — dann traegt der
      // Spiegel danach den Namen, und der Ausgangspegel kommt mit.
      const id = choice.startsWith('preset:') ? choice.slice(7) : null;
      if (id !== null && this.enginePresets.has(id)) {
        const changes = this.lastState ? presetChanges(this.enginePresets.get(id), this.lastState) : null;
        if (send(presetCommand(id, voice, nextId))) {
          this.pendingPreset = id;
          this.pendingText = changes === null ? 'Änderungsbeschreibung dieser Engine nicht verfügbar.'
            : presetChangesShort(changes);
          // Der Klang wechselt meist sofort, dann steht hier nichts. Bleibt die Bestätigung aus, sagt es die Notiz.
          this.showNotice('');
          this.noticeTimer = setTimeout(() => {
            if (this.pendingPreset === id) this.showNotice(PRESET_WARTET, PRESET_NOTICE_PENDING_MS);
          }, PRESET_NOTICE_AFTER_MS);
        }
        return;
      }
      for (const command of soundCommands(choice, voice, nextId)) {
        if (!send(command)) break;
      }
    });
    this.enginePresets = new Map();
  }

  /**
   * Ersetzt die eingebaute Liste durch die Tafel der Engine.
   *
   * Ersetzt und stellt nicht daneben. Zwei Preset-Listen in demselben
   * Feld waeren zwei Wahrheiten ueber dieselbe Sache — und die Engine hat
   * die, die auch gespeichert wird.
   */
  applyPalette(eintraege) {
    if (!Array.isArray(eintraege) || eintraege.length === 0) return;
    this.enginePresets = new Map(eintraege.map((p) => [p.id, p]));
    for (const alt of this.presetGruppen) alt.remove();
    this.presetGruppen = [];
    const familien = new Map();
    for (const p of eintraege) {
      const schublade = typeof p.gruppe === 'string' && p.gruppe ? p.gruppe : 'Presets';
      if (!familien.has(schublade)) familien.set(schublade, []);
      familien.get(schublade).push(p);
    }
    for (const [schublade, liste] of familien) {
      const gruppe = document.createElement('optgroup');
      gruppe.label = schublade;
      for (const p of liste) gruppe.append(new Option(p.name, `preset:${p.id}`));
      this.element.insertBefore(gruppe, this.basisGruppe);
      this.presetGruppen.push(gruppe);
    }
    if (!this.editing && this.element.value !== this.choice) {
      this.element.value = this.choice;
    }
  }

  /**
   * @param {string|null} [presetId] Was die Engine als Preset dieser Spur meldet.
   *   Sie weiss es, weil sie es gesetzt hat — das ist staerker als der Vergleich der
   *   Reglerwerte darunter, der bei zwei Presets mit gleichen Zahlen raten muesste.
   */
  update(kind, values, enabled, hasSample, presetId, gainDb, address = 'global') {
    const known = KLANGARTEN.find((k) => k.wert === kind);
    if (!known) return;
    this.kind = kind;
    this.hasSample = hasSample;
    if (this.address !== undefined && this.address !== address) {
      this.pendingPreset = null;
      this.showNotice('');
    }
    this.address = address;
    this.lastState = {kind, values, gainDb, hasSample};
    if (this.element.parentElement && this.notice.parentElement !== this.element.parentElement) {
      this.element.after(this.notice);
    }
    if (this.pendingPreset !== null && presetId === this.pendingPreset
      && presetMatchesState(this.enginePresets.get(this.pendingPreset), this.lastState)) {
      // Bestätigt ist, was man hört und was in der Liste steht. Was sich geändert hat, zeigt der Zeiger.
      this.showNotice('');
      this.element.title = this.pendingText;
      this.pendingPreset = null;
    }
    if (this.element.disabled !== !enabled) this.element.disabled = !enabled;
    if (this.element.dataset.klang !== kind) this.element.dataset.klang = kind;
    if (this.element.dataset.sample !== String(!!hasSample)) this.element.dataset.sample = String(!!hasSample);
    const gemeldet = typeof presetId === 'string' && this.enginePresets.has(presetId)
      ? this.enginePresets.get(presetId) : null;
    const p = gemeldet ?? presetFromState(kind, values);
    const controls = KLANG_REGLER[kind] ?? [];
    const defaults = controls.every((r) => !Number.isFinite(values?.[r.platz])
      || sameValue(DEFAULT_VALUES[r.platz], values[r.platz]));
    this.choice = p ? `preset:${p.id}`
      : kind === 'stumm' || !Array.isArray(values) || defaults
        ? kind : 'eigen';
    const name = p?.name ?? known.name;
    const label = `Klang und Preset der Stimme ${this.number + 1}: ${name}${hasSample
      ? ' — das geladene Sample hat Vorrang' : ''}`;
    if (this.element.getAttribute('aria-label') !== label) this.element.setAttribute('aria-label', label);
    if (!this.editing && this.element.value !== this.choice) this.element.value = this.choice;
  }

  /** Die Notiz unter dem Klangwähler, mit Ablauf. */
  showNotice(text, ms = 0) {
    clearTimeout(this.noticeTimer);
    if (this.notice.textContent !== text) this.notice.textContent = text;
    if (text && ms > 0) {
      this.noticeTimer = setTimeout(() => {
        if (this.notice.textContent === text) this.notice.textContent = '';
        if (this.pendingPreset !== null && text === PRESET_WARTET) this.pendingPreset = null;
      }, ms);
    }
  }
}

/** Der Satz, wenn die Engine den Klangwechsel nicht gleich bestätigt, und nach welcher Zeit er kommt. */
const PRESET_WARTET = 'Klang wechselt …';
const PRESET_NOTICE_AFTER_MS = 1200;
/** Wie lange auf die Bestätigung gewartet wird, ehe die Notiz geht. */
const PRESET_NOTICE_PENDING_MS = 10000;

/** Höchstens drei Änderungen mit Namen, der Rest gezählt. */
export function presetChangesShort(changes, max = 3) {
  if (!changes.length) return 'Klang- und Pegelwerte bleiben gleich.';
  const shown = changes.slice(0, max).join(' · ');
  return changes.length > max ? `${shown} · und ${changes.length - max} weitere` : shown;
}

/** Fokus nur nach eigenem Hinzufuegen; Einblenden veraendert niemals Klaenge. */
export class NewVoiceFocus {
  constructor() {
    this.highest = 0;
    this.pending = null;
  }

  request(index, state) {
    const untouched = (state?.klaenge?.[index] ?? 'stumm') === 'stumm'
      && ((state?.clips ?? 0) & (1 << index)) === 0
      && !(state?.muster?.[index] ?? []).some(Boolean);
    this.pending = index >= this.highest && untouched ? index : null;
  }

  observe(count) {
    this.highest = Math.max(this.highest, count);
    if (this.pending === null || this.pending >= count) return null;
    const index = this.pending;
    this.pending = null;
    return index;
  }

  cancel() { this.pending = null; }
}
