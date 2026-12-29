// Welche Fassung läuft hier wirklich? — die reine Rechnung.
//
// Ein Fehlerbericht ist nur so viel wert wie die Angabe, welche Fassung ihn
// erzeugt hat.

/** Dateiendungen, die die Engine als Datei der Oberfläche ausliefert. */
const UI_ENDUNGEN = new Set([
  'js', 'mjs', 'css', 'html', 'svg', 'png', 'ico', 'webp', 'woff', 'woff2', 'json', 'txt',
]);

/**
 * Die zwei Platzhalter, die die Engine beim Ausliefern einer Seite ersetzt
 * (`TOKEN_PLATZHALTER` und `NONCE_PLATZHALTER` in `engine/src/server/mod.rs`,
 * `liefere_html`). Das Manifest hasht die Datei MIT Platzhaltern; wer die
 * ausgelieferte Seite prüfen will, muss sie zurücksetzen.
 */
export const PLATZHALTER_TOKEN = ['%HADES', 'TOKEN%'].join('_');
export const PLATZHALTER_NONCE = ['%HADES', 'NONCE%'].join('_');

/**
 * Aus einem versiegelten Paket hat jedes Skript und jeder Stil eine feste Adresse.
 * Dafür setzt die Engine zwei Dinge in eine Seite: die Importkarte und den Abdruck
 * hinter jeder Adresse.
 */
const IMPORTKARTE = /<script type="importmap"[^>]*>[^<]*<\/script>/;
const ABDRUCK = /\?f=[0-9a-f]{16}(?=")/g;

/** So viele Zeichen des rohen `uiPatch` stehen höchstens im Bericht. */
const ROH_MAX = 600;

/** Breite der Marke links im Bericht; die längste („nicht im Paket", eingerückt) hat 16 Zeichen. */
const MARKE = 18;

/** Ordinal sortieren — wie `git ls-files` und das Manifest, nicht nach Sprache. */
function vergleichePfad(a, b) {
  if (a === b) return 0;
  return a < b ? -1 : 1;
}

/**
 * Die Manifestadresse einer ausgelieferten Datei: `/js/index.js` →
 * `ui/js/index.js`, mit oder ohne Abdruck dahinter, und `/` ist die Seite
 * `ui/index.html`.
 *
 * Fremde Herkunft, Routen ohne Dateiendung (`/laufzeit`, `/wellenform/a`,
 * `/projekt?name=…`) und Ordner sind keine Datei der Oberfläche → `null`.
 *
 * @param {string} adresse absolute oder relative URL
 * @param {string} herkunft `location.origin`
 * @returns {string|null}
 */
export function uiPfadAusUrl(adresse, herkunft) {
  let url;
  try {
    url = new URL(String(adresse), herkunft);
  } catch {
    return null;
  }
  if (url.origin !== herkunft) return null;
  let pfad;
  try {
    pfad = decodeURIComponent(url.pathname);
  } catch {
    return null;
  }
  if (pfad === '/') return 'ui/index.html';
  if (!pfad.startsWith('/') || pfad.endsWith('/') || pfad.includes('\\')) return null;
  const teile = pfad.split('/');
  if (teile.some((t) => t === '.' || t === '..')) return null;
  const name = teile[teile.length - 1];
  const punkt = name.lastIndexOf('.');
  if (punkt <= 0) return null;
  if (!UI_ENDUNGEN.has(name.slice(punkt + 1).toLowerCase())) return null;
  return `ui${pfad}`;
}

/**
 * Der Weg zurück: `ui/js/index.js` → `/js/index.js`. Jeder Abschnitt wird
 * kodiert; die Engine dekodiert ihn wieder.
 * @param {string} pfad
 * @returns {string|null}
 */
export function urlAusUiPfad(pfad) {
  if (typeof pfad !== 'string' || !pfad.startsWith('ui/') || pfad.length <= 3) return null;
  return `/${pfad.slice(3).split('/').map(encodeURIComponent).join('/')}`;
}

/**
 * Die UI-Einträge eines Manifests als Karte Pfad → SHA-256 (klein).
 *
 * Einträge ohne gültige Summe zählen nicht — sie wären ein Paket, das
 * `HadesRuntimePruefen` gar nicht starten ließe.
 *
 * @param {object|null|undefined} manifest
 * @returns {Map<string, string>}
 */
export function manifestUiKarte(manifest) {
  const karte = new Map();
  const liste = Array.isArray(manifest?.ui) ? manifest.ui : [];
  for (const eintrag of liste) {
    const pfad = typeof eintrag?.path === 'string' ? eintrag.path.split('\\').join('/') : '';
    const summe = typeof eintrag?.sha256 === 'string' ? eintrag.sha256.toLowerCase() : '';
    if (pfad.startsWith('ui/') && /^[0-9a-f]{64}$/.test(summe)) karte.set(pfad, summe);
  }
  return karte;
}

/** Sammelt jede Zeichenkette, die mit `ui/` beginnt — gleich in welchem Feld. */
function sammleUiPfade(wert, tiefe) {
  if (tiefe > 4 || wert === null || wert === undefined) return [];
  if (typeof wert === 'string') {
    const pfad = wert.split('\\').join('/');
    return pfad.startsWith('ui/') ? [pfad] : [];
  }
  if (Array.isArray(wert)) return wert.flatMap((w) => sammleUiPfade(w, tiefe + 1));
  if (typeof wert === 'object') return Object.values(wert).flatMap((w) => sammleUiPfade(w, tiefe + 1));
  return [];
}

/**
 * Das Feld kennt kein Skript im Repo. Bekannt sind nur `kind` und `sourceCommit`.
 * Darum wird nichts geraten.
 *
 * @param {object|null|undefined} manifest
 * @returns {{art: string, commit: string, dateien: string[], roh: string}|null}
 */
export function uiNachtrag(manifest) {
  const roh = manifest?.uiPatch;
  if (roh === undefined || roh === null) return null;
  const art = typeof roh?.kind === 'string' ? roh.kind : '';
  const commit = typeof roh?.sourceCommit === 'string' ? roh.sourceCommit : '';
  const dateien = [...new Set(sammleUiPfade(roh, 0))].sort(vergleichePfad);
  let text;
  try {
    text = JSON.stringify(roh) ?? String(roh);
  } catch {
    text = String(roh);
  }
  if (text.length > ROH_MAX) text = `${text.slice(0, ROH_MAX)} …`;
  return { art, commit, dateien, roh: text };
}

export function kurzCommit(commit) {
  return typeof commit === 'string' ? commit.trim().slice(0, 7).toLowerCase() : '';
}

/**
 * Die Kennung des Pakets: der Ordner, in dem `manifest.json` liegt
 * (`runtime/releases/<kennung>/`). Ohne Paket: leer.
 *
 * @param {object|null|undefined} laufzeit Antwort von `/laufzeit`
 * @returns {string}
 */
export function paketKennung(laufzeit) {
  if (!laufzeit?.runtimeManifest) return '';
  if (typeof laufzeit.runtimeBundle === 'string' && laufzeit.runtimeBundle) return laufzeit.runtimeBundle;
  const pfad = typeof laufzeit.runtimeManifestPath === 'string' ? laufzeit.runtimeManifestPath : '';
  const teile = pfad.split(/[\\/]+/).filter(Boolean);
  return teile.length >= 2 ? teile[teile.length - 2] : '';
}

/**
 * Die Zeile „Programmstand": sieben Zeichen Quellcommit. Leer, solange die Engine
 * nichts gesagt hat: Eine geratene Angabe wäre schlimmer als keine.
 *
 * @param {object|null|undefined} laufzeit
 * @returns {string}
 */
export function standKurz(laufzeit) {
  if (!laufzeit || typeof laufzeit !== 'object') return '';
  const commit = kurzCommit(laufzeit.runtimeManifest?.sourceCommit);
  if (commit) {
    const nachtrag = uiNachtrag(laufzeit.runtimeManifest);
    if (!nachtrag) return commit;
    const von = kurzCommit(nachtrag.commit);
    return von ? `${commit} + Nachtrag ${von}` : `${commit} + Nachtrag`;
  }
  return laufzeit.legacy === true ? 'ohne Paket gestartet' : '';
}

/**
 * Ersetzt jedes Vorkommen einer Bytefolge. Gibt die Eingabe selbst zurück,
 * wenn nichts vorkommt.
 *
 * @param {Uint8Array} bytes
 * @param {Uint8Array} suche
 * @param {Uint8Array} ersatz
 * @returns {Uint8Array}
 */
export function ersetzeBytes(bytes, suche, ersatz) {
  if (!suche.length || bytes.length < suche.length) return bytes;
  const teile = [];
  let laenge = 0;
  let anfang = 0;
  let i = 0;
  const letzte = bytes.length - suche.length;
  while (i <= letzte) {
    let gleich = true;
    for (let k = 0; k < suche.length; k += 1) {
      if (bytes[i + k] !== suche[k]) {
        gleich = false;
        break;
      }
    }
    if (gleich) {
      teile.push(bytes.subarray(anfang, i), ersatz);
      laenge += i - anfang + ersatz.length;
      i += suche.length;
      anfang = i;
    } else {
      i += 1;
    }
  }
  if (!teile.length) return bytes;
  teile.push(bytes.subarray(anfang));
  laenge += bytes.length - anfang;
  const aus = new Uint8Array(laenge);
  let stelle = 0;
  for (const teil of teile) {
    aus.set(teil, stelle);
    stelle += teil.length;
  }
  return aus;
}

/**
 * Die Nonce einer ausgelieferten Seite aus ihrer Content-Security-Policy.
 * Kopfzeile und Attribut kommen in der Engine aus derselben Variablen.
 *
 * @param {string|null|undefined} csp
 * @returns {string} leer, wenn keine da ist
 */
export function nonceAusCsp(csp) {
  const treffer = /'nonce-([^']*)'/.exec(typeof csp === 'string' ? csp : '');
  return treffer ? treffer[1] : '';
}

/**
 * Setzt eine ausgelieferte Seite in ihre Dateiform zurück: Sitzungsschlüssel
 * und Nonce werden wieder die Platzhalter, die in der Datei stehen; aus einem
 * Paket gehen auch die Importkarte und die festen Adressen wieder heraus.
 *
 * `null`, wenn der Schlüssel in der Antwort nicht vorkommt. Jede Seite trägt ihn
 * genau einmal (Test `beide_seiten_tragen_beide_platzhalter_genau_einmal` in
 * `server/mod.rs`); fehlt er, hat eine andere Engine geantwortet als die, die
 * diese Seite ausgeliefert hat (neuer Prozess, neuer Schlüssel).
 *
 * @param {Uint8Array} bytes
 * @param {string} token der Sitzungsschlüssel dieser Seite
 * @param {string} nonce die Nonce genau dieser Antwort
 * @returns {Uint8Array|null}
 */
export function seiteZurueck(bytes, token, nonce) {
  const kodierer = new TextEncoder();
  let aus = bytes;
  if (nonce) aus = ersetzeBytes(aus, kodierer.encode(nonce), kodierer.encode(PLATZHALTER_NONCE));
  if (token) {
    const vorher = aus;
    aus = ersetzeBytes(aus, kodierer.encode(token), kodierer.encode(PLATZHALTER_TOKEN));
    if (aus === vorher) return null;
  }
  const text = new TextDecoder('utf-8', { ignoreBOM: true }).decode(aus);
  const ohne = text.replace(IMPORTKARTE, '').replace(ABDRUCK, '');
  return ohne === text ? aus : kodierer.encode(ohne);
}

/** Bytes als kleine Hexzahl. */
export function hexAus(puffer) {
  const bytes = puffer instanceof Uint8Array ? puffer : new Uint8Array(puffer);
  let text = '';
  for (const b of bytes) text += b.toString(16).padStart(2, '0');
  return text;
}

/**
 * SHA-256 über Web Crypto. Auf `http://127.0.0.1` gibt es sie (eine
 * Loopback-Adresse gilt als sicherer Kontext), auf einer fremden Adresse
 * nicht — dann scheitert die Prüfung mit Grund, statt zu raten.
 *
 * @param {Uint8Array} bytes
 * @returns {Promise<string>}
 */
export async function sha256Hex(bytes, subtle = globalThis.crypto?.subtle) {
  if (!subtle?.digest) throw new Error('Prüfsumme in diesem Browser nicht verfügbar');
  return hexAus(await subtle.digest('SHA-256', bytes));
}

/**
 * Merkt sich, welche Dateien der Oberfläche die Seite geladen hat — aus der
 * Resource-Timing-Liste des Browsers (`{name, responseStatus}`).
 *
 * Die Seite selbst steht nicht in dieser Liste (sie ist die Navigation) und
 * wird bei den Aufträgen eigens dazugenommen.
 *
 * @param {string} herkunft `location.origin`
 */
export function geladeneSammler(herkunft) {
  /** @type {Map<string, {pfad: string, url: string, status: number}>} */
  const nachUrl = new Map();
  return {
    /** @param {Iterable<{name?: string, responseStatus?: number, initiatorType?: string}>|null|undefined} eintraege */
    merke(eintraege) {
      for (const eintrag of eintraege ?? []) {
        const url = typeof eintrag?.name === 'string' ? eintrag.name : '';
        // Eigene Hashabrufe sind keine vom Pult benutzten Module/Stile.
        if (!url || nachUrl.has(url) || ['fetch', 'xmlhttprequest'].includes(eintrag?.initiatorType)) continue;
        const pfad = uiPfadAusUrl(url, herkunft);
        if (!pfad) continue;
        nachUrl.set(url, { pfad, url, status: Number(eintrag.responseStatus) || 0 });
      }
    },
    get anzahl() {
      return nachUrl.size;
    },
    /**
     * Jede geladene Datei genau einmal, nach Pfad sortiert.
     *
     * `only-if-cached` verhindert neue Antworten bei einem Cacheverlust. Ein fehlender
     * Eintrag ist nicht prüfbar; er wird niemals durch den aktuellen Plattenstand
     * ersetzt.
     *
     * @param {string} seitenUrl `location.href`
     * @returns {Array<{pfad: string, url: string, cache: string}>}
     */
    auftraege(seitenUrl) {
      const nachPfad = new Map();
      const seite = uiPfadAusUrl(seitenUrl, herkunft);
      if (seite) nachPfad.set(seite, { pfad: seite, url: urlAusUiPfad(seite), cache: 'only-if-cached' });
      for (const e of nachUrl.values()) {
        if (nachPfad.has(e.pfad)) continue;
        const seiteAuch = e.pfad.endsWith('.html');
        nachPfad.set(e.pfad, {
          pfad: e.pfad,
          url: seiteAuch ? urlAusUiPfad(e.pfad) : e.url,
          cache: 'only-if-cached',
          ...(e.status === 404 || e.status === 410 ? { status: e.status } : {}),
        });
      }
      return [...nachPfad.values()].sort((a, b) => vergleichePfad(a.pfad, b.pfad));
    },
  };
}

/**
 * Jede UI-Datei eines Manifests als Prüfauftrag, frisch von der Engine.
 * @param {Map<string, string>} karte aus `manifestUiKarte`
 * @returns {Array<{pfad: string, url: string, cache: string}>}
 */
export function paketAuftraege(karte) {
  return [...karte.keys()]
    .sort(vergleichePfad)
    .map((pfad) => ({ pfad, url: urlAusUiPfad(pfad), cache: 'no-store' }));
}

/**
 * Holt und hasht eine Liste von Dateien, höchstens `gleichzeitig` zugleich.
 *
 * `holen(url, cache)` liefert `{status, bytes, csp}`. Eine Seite, die mit
 * eigener Richtlinie kommt (`liefere_html` in der Engine), wird vor dem
 * Hashen in ihre Dateiform zurückgesetzt; fehlt dafür der Schlüssel oder die
 * Nonce, heißt das Ergebnis „nicht prüfbar" — und nicht „weicht ab".
 *
 * @param {{
 *   auftraege: Array<{pfad: string, url: string|null, cache: string}>,
 *   holen: (url: string, cache: string) => Promise<{status: number, bytes?: Uint8Array, csp?: string|null}>,
 *   hashe?: (bytes: Uint8Array) => Promise<string>,
 *   token?: string,
 *   gleichzeitig?: number,
 * }} auftrag
 * @returns {Promise<Array<{pfad: string, sha256: string|null, status: number, grund: string}>>}
 */
export async function pruefeDateien({ auftraege, holen, hashe = sha256Hex, token = '', gleichzeitig = 6 }) {
  const liste = Array.isArray(auftraege) ? auftraege : [];
  const ergebnis = new Array(liste.length);
  let naechster = 0;

  async function pruefeEine({ pfad, url, cache, status: geladenStatus }) {
    if (!url) return { pfad, sha256: null, status: 0, grund: 'keine Adresse' };
    if (geladenStatus === 404 || geladenStatus === 410) {
      return { pfad, sha256: null, status: geladenStatus, grund: `HTTP ${geladenStatus} beim Laden` };
    }
    if (cache === 'only-if-cached' && pfad.endsWith('.html')) {
      return { pfad, sha256: null, status: 0, grund: 'geladene Seite wegen no-store nicht gespeichert; aktuelle Datei siehe Paketprüfung' };
    }
    let antwort;
    try {
      antwort = await holen(url, cache);
    } catch (fehler) {
      return { pfad, sha256: null, status: 0, grund: `nicht lesbar: ${fehler?.message ?? fehler}` };
    }
    const status = Number(antwort?.status) || 0;
    if (cache === 'only-if-cached' && status === 504) {
      return { pfad, sha256: null, status, grund: 'geladene Datei nicht mehr im Browsercache; kein neuer Abruf' };
    }
    if (status < 200 || status > 299) return { pfad, sha256: null, status, grund: `HTTP ${status}` };
    let bytes = antwort.bytes instanceof Uint8Array ? antwort.bytes : new Uint8Array(0);
    const csp = typeof antwort.csp === 'string' ? antwort.csp : '';
    if (pfad.endsWith('.html') && csp) {
      const nonce = nonceAusCsp(csp);
      if (!token || !nonce) {
        return { pfad, sha256: null, status, grund: 'eingesetzte Werte der Seite unbekannt' };
      }
      const datei = seiteZurueck(bytes, token, nonce);
      if (!datei) {
        return { pfad, sha256: null, status, grund: 'Sitzungsschlüssel nicht in der Antwort – antwortet eine andere Engine?' };
      }
      bytes = datei;
    }
    try {
      return { pfad, sha256: String(await hashe(bytes)).toLowerCase(), status, grund: '' };
    } catch (fehler) {
      return { pfad, sha256: null, status, grund: String(fehler?.message ?? fehler) };
    }
  }

  async function arbeite() {
    while (naechster < liste.length) {
      const i = naechster;
      naechster += 1;
      ergebnis[i] = await pruefeEine(liste[i]);
    }
  }

  const zahl = Math.max(1, Math.min(Number(gleichzeitig) || 1, liste.length));
  await Promise.all(Array.from({ length: zahl }, arbeite));
  return ergebnis;
}

/**
 * Hält geprüfte Dateien gegen das Manifest.
 *
 * - `passen`: Summe gleich.
 * - `abweichend`: Summe anders (`ist`, `soll`).
 * - `fehlend`: die Engine kennt die Datei nicht (404/410).
 * - `fremd`: geladen, aber nicht im Paket.
 * - `unklar`: nicht prüfbar (Netz, anderer Status, keine Summe) — mit Grund.
 *
 * Jeder Pfad zählt einmal; alle Listen nach Pfad sortiert.
 *
 * @param {Map<string, string>} karte aus `manifestUiKarte`
 * @param {Array<{pfad: string, sha256?: string|null, status?: number, grund?: string}>} gepruefte
 */
export function abgleich(karte, gepruefte) {
  const ergebnis = { geprueft: 0, passen: [], abweichend: [], fehlend: [], fremd: [], unklar: [] };
  const gesehen = new Set();
  for (const e of gepruefte ?? []) {
    if (!e || typeof e.pfad !== 'string' || gesehen.has(e.pfad)) continue;
    gesehen.add(e.pfad);
    ergebnis.geprueft += 1;
    const soll = karte.get(e.pfad) ?? null;
    const status = Number(e.status) || 0;
    if (status === 404 || status === 410) {
      ergebnis.fehlend.push({ pfad: e.pfad, status, imPaket: soll !== null });
    } else if (typeof e.sha256 !== 'string' || !e.sha256) {
      ergebnis.unklar.push({ pfad: e.pfad, grund: e.grund || (status ? `HTTP ${status}` : 'keine Summe') });
    } else if (soll === null) {
      ergebnis.fremd.push({ pfad: e.pfad, ist: e.sha256 });
    } else if (soll !== e.sha256.toLowerCase()) {
      ergebnis.abweichend.push({ pfad: e.pfad, ist: e.sha256.toLowerCase(), soll });
    } else {
      ergebnis.passen.push(e.pfad);
    }
  }
  const nachPfad = (a, b) => vergleichePfad(a.pfad ?? a, b.pfad ?? b);
  for (const liste of Object.values(ergebnis)) if (Array.isArray(liste)) liste.sort(nachPfad);
  return ergebnis;
}

/** Passt alles? Erst ab einer geprüften Datei — null Dateien sind kein Freispruch. */
export function abgleichSauber(ergebnis) {
  return !!ergebnis && ergebnis.geprueft > 0 && ergebnis.passen.length === ergebnis.geprueft;
}

/**
 * Muss man es wissen? Eine Datei weicht ab, fehlt oder gehört nicht zum Paket. „Nicht prüfbar“ allein ist kein Alarm.
 */
export function abgleichAlarm(ergebnis) {
  return !!ergebnis && ergebnis.abweichend.length + ergebnis.fehlend.length + ergebnis.fremd.length > 0;
}

/**
 * Der Abgleich in einer Zeile: „41 von 41 passen" oder
 * „39 von 41 passen · 1 weicht ab · 1 fehlt".
 */
export function dateienKurz(ergebnis) {
  if (!ergebnis || !ergebnis.geprueft) return '';
  const teile = [`${ergebnis.passen.length} von ${ergebnis.geprueft} passen`];
  const n = (liste, eins, viele) => (liste.length ? `${liste.length} ${liste.length === 1 ? eins : viele}` : '');
  for (const teil of [
    n(ergebnis.abweichend, 'weicht ab', 'weichen ab'),
    n(ergebnis.fehlend, 'fehlt', 'fehlen'),
    n(ergebnis.fremd, 'nicht im Paket', 'nicht im Paket'),
    n(ergebnis.unklar, 'nicht prüfbar', 'nicht prüfbar'),
  ]) {
    if (teil) teile.push(teil);
  }
  return teile.join(' · ');
}

/**
 * Die Namen hinter der Zeile „Dateien“, für den Tooltip. Leer, wenn alles passt.
 */
export function dateienTitel(ergebnis, max = 8) {
  if (!ergebnis) return '';
  const zeilen = [
    ...ergebnis.abweichend.map((a) => `weicht ab: ${a.pfad}`),
    ...ergebnis.fehlend.map((f) => `fehlt: ${f.pfad}`),
    ...ergebnis.fremd.map((f) => `nicht im Paket: ${f.pfad}`),
    ...ergebnis.unklar.map((u) => `nicht prüfbar: ${u.pfad}`),
  ];
  if (zeilen.length <= max) return zeilen.join('\n');
  return [...zeilen.slice(0, max), `und ${zeilen.length - max} weitere`].join('\n');
}

/**
 * Die Zeile „Protokoll“: Version der Engine und ihr Bau — und die Version,
 * die diese Oberfläche erwartet, sobald sie nicht dieselbe ist. Die
 * Oberfläche prüft das sonst nirgends; ein Unterschied hiesse, dass Befehle
 * und Ereignisse aneinander vorbeigehen.
 *
 * @param {number|null} engine aus `hello.protocolVersion`
 * @param {number} oberflaeche `PROTOKOLL_VERSION`
 * @param {string|null} engineVersion
 * @param {string|null|undefined} profil `buildProfile` aus `/laufzeit`
 * @returns {{text: string, passt: boolean}}
 */
export function protokollZeile(engine, oberflaeche, engineVersion, profil) {
  if (engine === null || engine === undefined) return { text: '—', passt: true };
  const bau = profil ? ` (${profil})` : '';
  const passt = Number(engine) === Number(oberflaeche);
  const text = `v${engine} · Engine ${engineVersion ?? '?'}${bau}${passt ? '' : ` · Oberfläche erwartet v${oberflaeche}`}`;
  return { text, passt };
}

/** Ortszeit als `JJJJ-MM-TT hh:mm:ss`. */
export function zeitLokal(datum) {
  if (!(datum instanceof Date) || Number.isNaN(datum.getTime())) return '';
  const z = (n) => String(n).padStart(2, '0');
  return `${datum.getFullYear()}-${z(datum.getMonth() + 1)}-${z(datum.getDate())} `
    + `${z(datum.getHours())}:${z(datum.getMinutes())}:${z(datum.getSeconds())}`;
}

/** Eine Dauer in Worten: „2 h 14 min", „3 min 5 s", „12 s". */
export function dauerText(ms) {
  if (!Number.isFinite(ms) || ms < 0) return '';
  const sekunden = Math.floor(ms / 1000);
  const h = Math.floor(sekunden / 3600);
  const m = Math.floor((sekunden % 3600) / 60);
  const s = sekunden % 60;
  if (h) return `${h} h ${m} min`;
  if (m) return `${m} min ${s} s`;
  return `${s} s`;
}

/** Tausender mit Leerzeichen: 12345678 → „12 345 678". */
function tausender(n) {
  return String(Math.round(n)).replace(/\B(?=(\d{3})+(?!\d))/g, ' ');
}

/** Zwölf Zeichen einer Summe reichen, um eine Datei wiederzuerkennen. */
function kurzSumme(summe) {
  return typeof summe === 'string' && summe ? summe.slice(0, 12) : '—';
}

function zeile(marke, wert) {
  return `${marke.padEnd(MARKE)}${wert}`;
}

/** Ja/nein/unbekannt als Zusatz hinter einem Pfad. */
function lageImPaket(wert) {
  if (wert === true) return ' · im Paket';
  if (wert === false) return ' · NICHT im Paket';
  return '';
}

/** Die Einzelzeilen eines Abgleichs, eingerückt unter seiner Summenzeile. */
function abgleichZeilen(ergebnis, istWort) {
  const aus = [];
  const einzug = (marke, wert) => `  ${marke.padEnd(MARKE - 2)}${wert}`;
  for (const a of ergebnis.abweichend) {
    aus.push(einzug('weicht ab', `${a.pfad} · ${istWort} ${kurzSumme(a.ist)} · Paket ${kurzSumme(a.soll)}`));
  }
  for (const f of ergebnis.fehlend) {
    aus.push(einzug('fehlt', `${f.pfad} (HTTP ${f.status}${f.imPaket ? '' : ', auch nicht im Paket'})`));
  }
  for (const f of ergebnis.fremd) {
    aus.push(einzug('nicht im Paket', `${f.pfad} · ${istWort} ${kurzSumme(f.ist)}`));
  }
  for (const u of ergebnis.unklar) aus.push(einzug('nicht prüfbar', `${u.pfad} · ${u.grund}`));
  return aus;
}

/**
 * Der Textblock hinter „Diagnose kopieren": alles, was einen Fehlerbericht einer Fassung
 * zuordnet.
 *
 * @param {{
 * jetzt: Date,
 * seite: string,
 * browser: string,
 * laufzeit: object|null,
 * laufzeitFehler?: string,
 * uiProtokoll: number,
 * verbindung?: {zustand?: string, protokoll?: number|null, engineVersion?: string|null,
 * sitzung?: number|null, laeuftMs?: number|null}|null,
 * geladen?: {liste: Array<object>, ergebnis: object|null}|null,
 * paket?: {liste: Array<object>, ergebnis: object}|null,
 * }} d
 * @returns {string}
 */
export function diagnoseText(d) {
  const z = [];
  const lz = d.laufzeit && typeof d.laufzeit === 'object' ? d.laufzeit : null;
  const manifest = lz?.runtimeManifest ?? null;
  const v = d.verbindung ?? {};

  z.push('DJ HADES – welche Fassung hier läuft');
  z.push(zeile('erstellt', `${zeitLokal(d.jetzt)} Ortszeit · ${d.jetzt instanceof Date ? d.jetzt.toISOString() : ''}`));
  z.push(zeile('Seite', String(d.seite ?? '')));
  z.push(zeile('Browser', String(d.browser ?? '')));
  if (v.zustand) z.push(zeile('Verbindung', v.zustand));
  z.push('');

  if (!lz) {
    z.push(zeile('Laufzeit', `nicht abrufbar${d.laufzeitFehler ? `: ${d.laufzeitFehler}` : ''}`));
  } else if (manifest) {
    z.push(zeile('Paket', paketKennung(lz) || '(Kennung unbekannt)'));
    if (manifest.createdUtc) z.push(zeile('gebaut', String(manifest.createdUtc)));
    z.push(zeile('Quellcommit', String(manifest.sourceCommit ?? '—')));
    const nachtrag = uiNachtrag(manifest);
    if (nachtrag) {
      const dateien = nachtrag.dateien.length
        ? ` · ${nachtrag.dateien.length} ${nachtrag.dateien.length === 1 ? 'Datei' : 'Dateien'}: ${nachtrag.dateien.join(', ')}`
        : '';
      z.push(zeile('UI-Nachtrag', `${nachtrag.art || 'ohne Art'}${nachtrag.commit ? ` aus ${nachtrag.commit}` : ''}${dateien}`));
      z.push(zeile('', nachtrag.roh));
    } else {
      z.push(zeile('UI-Nachtrag', 'keiner vermerkt'));
    }
    if (lz.runtimeManifestPath) z.push(zeile('Manifest', String(lz.runtimeManifestPath)));
  } else if (lz.legacy === true) {
    z.push(zeile('Paket', 'ohne Paket gestartet – die Engine nennt keinen Quellcommit'));
  } else {
    z.push(zeile('Paket', 'unbekannt – die Engine nennt weder Paket noch Rückfall'));
  }

  const engineProtokoll = lz?.protocolVersion ?? v.protokoll ?? null;
  const protokolle = [`Engine v${engineProtokoll ?? '?'}`, `Oberfläche v${d.uiProtokoll}`];
  if (manifest?.protocolVersion !== undefined) protokolle.push(`Paket v${manifest.protocolVersion}`);
  const verschieden = new Set(
    [engineProtokoll, d.uiProtokoll, manifest?.protocolVersion].filter((x) => x !== undefined && x !== null).map(Number),
  ).size > 1;
  z.push(zeile('Protokoll', `${protokolle.join(' · ')}${verschieden ? ' – PASST NICHT' : ''}`));

  const engine = [lz?.engineVersion ?? v.engineVersion ?? '?'];
  if (lz?.buildProfile) engine.push(String(lz.buildProfile));
  if (lz?.pid !== undefined) engine.push(`PID ${lz.pid}`);
  if (Number.isFinite(v.sitzung)) engine.push(`Sitzung #${v.sitzung}`);
  if (Number.isFinite(v.laeuftMs)) engine.push(`läuft ${dauerText(v.laeuftMs)}`);
  z.push(zeile('Engine', engine.join(' · ')));
  if (lz?.executable) {
    let exe = `${lz.executable}${lageImPaket(lz.executableInBundle)}`;
    if (Number.isFinite(lz.executableBytes)) exe += ` · ${tausender(lz.executableBytes)} Byte`;
    if (Number.isFinite(lz.executableModifiedUnixMs)) exe += ` · Datei vom ${zeitLokal(new Date(lz.executableModifiedUnixMs))}`;
    z.push(zeile('EXE', exe));
  }
  if (typeof manifest?.engine?.sha256 === 'string') {
    z.push(zeile('EXE laut Paket', `SHA-256 ${manifest.engine.sha256.toLowerCase()}`));
  }
  if (lz?.uiDirectory) z.push(zeile('Oberfläche', `${lz.uiDirectory}${lageImPaket(lz.uiDirectoryInBundle)}`));
  z.push('');

  if (manifest) {
    z.push('Dateien der Oberfläche, SHA-256 gegen das Paket');
    const geladen = d.geladen?.ergebnis ?? null;
    z.push(zeile('geladen', geladen ? dateienKurz(geladen) : 'nicht geprüft'));
    if (geladen) z.push(...abgleichZeilen(geladen, 'geladen'));
    const paket = d.paket?.ergebnis ?? null;
    z.push(zeile('im Paket', paket ? dateienKurz(paket) : 'nicht geprüft'));
    if (paket) z.push(...abgleichZeilen(paket, 'Platte'));
    z.push('');
    z.push('Prüfgrundlage: geladen = vorhandene Browserantworten; im Paket = frischer Abruf.');
    z.push('Eine verworfene oder nachträglich ersetzte Browserantwort belegt die ausgeführte Fassung nicht.');
    z.push('Die HTML-Quelle wird nicht gespeichert und bleibt in der Prüfung der geladenen Dateien unbekannt.');
    z.push('SHA-256 je beobachteter Datei:');
    for (const e of d.geladen?.liste ?? []) {
      z.push(`  ${e.pfad}  ${e.sha256 || `— ${e.grund || 'keine Summe'}`}`);
    }
  } else {
    const warum = lz ? 'ohne Paket kein Vergleich' : 'ohne Antwort der Engine kein Vergleich';
    z.push(`Dateien der Oberfläche, SHA-256 der geladenen (${warum})`);
    const liste = [...(d.geladen?.liste ?? [])].filter((e) => e && typeof e.pfad === 'string')
      .sort((a, b) => vergleichePfad(a.pfad, b.pfad));
    if (!liste.length) z.push('  nicht geprüft');
    const breite = Math.min(60, Math.max(0, ...liste.map((e) => e.pfad.length)));
    for (const e of liste) {
      z.push(`  ${e.pfad.padEnd(breite)}  ${e.sha256 || `— ${e.grund || 'keine Summe'}`}`);
    }
  }
  return `${z.join('\n')}\n`;
}
