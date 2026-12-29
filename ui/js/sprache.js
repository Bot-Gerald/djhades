// Der Dolmetscher: Das Programm schreibt deutsch, der Schirm zeigt auf Wunsch englisch.
//
// Ein gewöhnliches Skript, als Erstes im Kopf jeder Seite.
(() => {
  'use strict';
  const SCHLUESSEL = 'hades-sprache';
  let wahl = null;
  try { wahl = localStorage.getItem(SCHLUESSEL); } catch { /* privater Modus: dann entscheidet der Rechner */ }
  const sprache = wahl === 'de' || wahl === 'en' ? wahl : /^de\b/i.test(navigator.language || 'de') ? 'de' : 'en';
  const api = { sprache, wahl: wahl === 'de' || wahl === 'en' ? wahl : null, text: (t) => t, suche: (t) => t, komma: ',', fehlt: window.hadesSpracheFehlt ?? null,
    waehle(neu) { try { if (neu === 'de' || neu === 'en') localStorage.setItem(SCHLUESSEL, neu); else localStorage.removeItem(SCHLUESSEL); } catch { return false; } return true; } };
  Object.defineProperty(window, 'hadesSprache', { value: api });
  if (sprache === 'de') return;

  let buch;
  try { // Örtlich und vor dem ersten Bild: Käme das Wörterbuch später, stünde die Seite erst deutsch da.
    const x = new XMLHttpRequest(); x.open('GET', 'sprache/en.json', false); x.send();
    buch = JSON.parse(x.responseText);
  } catch { return; } // ohne Wörterbuch bleibt es deutsch
  document.documentElement.lang = 'en';
  api.komma = '.';

  // ── Übersetzen ──────────────────────────────────────────────────────────────────────────────────────────────────

  const FUELLWORT = /\b(?:und|oder|nicht|kein|keine|ist|wird|sind|mit|ohne|der|die|das|den|dem|ein|eine|einen|einer|eines|einem|dieser|diese|dieses|diesem|auf|von|vom|zum|zur|bei|noch|alle|bis|im|aus|nach|vor)\b/, DEUTSCH = new RegExp(`[ÄÖÜäöüß„]|${FUELLWORT.source}`);
  const glatt = (t) => t.replace(/\u00ad/g, '').replace(/\s+/g, ' ').trim();
  const LUECKE = /\{\}/g, ZAHL = /[-−+±]?\d+(?:[.,:]\d+)*/g, BUCHSTABE = /[A-Za-zÄÖÜäöüß]/;
  const genau = new Map(), mitZahl = new Map(), muster = [], davor = [], dahinter = [], englisch = new Set();
  const heil = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  /** `{}` der Reihe nach oder `{1}`, `{2}` nach Nummer füllen, mit Ausrufezeichen (`{!}`, `{!1}`) unübersetzt: Dort steht ein Name des Nutzers. `{s}` ist
   * die Mehrzahl zur Zahl davor, `{entry|entries}` eine unregelmäßige. */
  const EINE = /^[-−+±]?1$/, fuelle = (en, werte) => {
    let i = 0, zahl = null;
    return en.replace(/\{(?:!?(\d+)|!|(s)|([^{}|]*)\|([^{}|]*))?\}/g, (_, n, s, ein, mehr) => {
      if (s) return EINE.test(zahl) ? '' : 's';
      if (mehr !== undefined) return EINE.test(zahl) ? ein : mehr;
      const v = werte[n ? n - 1 : i++] ?? '';
      if (/^[-−+±]?\d/.test(v)) zahl = v;
      return v;
    });
  };
  /** Welche Lücken stehen in Anführungszeichen? Dort steht ein Name. „…“, "…" und „…" kommen vor; das schließende öffnet nichts. */
  const namensluecken = (stuecke) => { let offen = false; return stuecke.map((s) => { for (const c of s) if (c === '„') offen = true; else if (c === '“' || c === '”') offen = false; else if (c === '"') offen = !offen; return offen; }); };
  for (const [de, wort] of Object.entries(buch)) {
    const en = wort || de; // leer heißt: im Englischen gleich
    if (!wort && /^[a-zäöüß]+$/.test(de) && FUELLWORT.test(de)) continue; // „ein“ als Kennung im Quelltext ist kein englisches Wort
    if (de.includes('{}')) {
      // Lauter Zahlen in den Lücken: ein Griff in die Tafel statt einer Suche. Zahlen, die fest im Satz stehen, zählen mit.
      const luecken = [], fest = []; let k = 0;
      const schluessel = de.trim().replace(LUECKE, '\u0001').replace(/\u0001|[-−+±]?\d+(?:[.,:]\d+)*/g, (m) => { if (m === '\u0001') luecken.push(k); else fest.push([k, m]); k += 1; return '\u0001'; });
      if (!mitZahl.has(schluessel)) mitZahl.set(schluessel, []); mitZahl.get(schluessel).push({ en: en.trim(), luecken, fest });
      const stuecke = de.trim().split('{}'), anker = stuecke.reduce((a, s) => (s.length > a.length ? s : a), ''), woerter = stuecke.join('').replace(/[^A-Za-zÄÖÜäöüß„“"]/g, '').length;
      if (woerter >= 4) muster.push({ anker, laenge: woerter, re: null, stuecke, en: en.trim(), name: namensluecken(stuecke) }); // weniger fester Text träfe alles Mögliche
      continue;
    }
    if (de.trim() === de) {
      genau.set(de, en); englisch.add(en);
      if (/^[,.;:·–—)“]/.test(de) && BUCHSTABE.test(de)) dahinter.push([de, en]); // „, in der Leiter“ steht hinter einem Namen,
      if (/[,:·–—(„]$/.test(de) && BUCHSTABE.test(de)) davor.push([de, en]); // „Spur „“ davor
      continue;
    }
    // Mit Leerraum am Rand: Der Code hängt es an etwas an.
    if (de.length > 2 && BUCHSTABE.test(de)) { if (de.startsWith(' ')) dahinter.push([de, en]); if (de.endsWith(' ')) davor.push([de, en]); }
  }
  muster.sort((a, b) => b.laenge - a.laenge); davor.sort((a, b) => b[0].length - a[0].length); dahinter.sort((a, b) => b[0].length - a[0].length);

  /** 0,90 wird 0.90, 3.717 wird 3,717; dazu die zwei Einheiten, die im Englischen anders heißen, und das Prozent ohne Lücke. */
  const zahlen = (t) => t.replace(/(?<![\d.,])(\d{1,3}(?:\.\d{3})+)(,\d+)?(?!\d|\.\w)|(\d),(?=\d)/g, (_, g, r, z) => (g ? g.replace(/\./g, ',') + (r ? `.${r.slice(1)}` : '') : `${z}.`))
    .replace(/(\d)([ \u00a0]?)HT\b/g, '$1$2st').replace(/(\d)([ \u00a0]?)Okt\b/g, '$1$2oct'); // das Prozent rückt in `raus` heran

  /** Was in einer Lücke steht: ein Wort, eine Zahl oder selbst ein Satz. Leerraum am Rand gehört zum Satz drumherum und bleibt. */
  const einsatz = (v, streng, lang = 0) => {
    const k = v.trim(), x = BUCHSTABE.test(k) ? genau.get(k) ?? satz(k, 2) : undefined;
    return x !== undefined ? v.replace(k, () => x) : BUCHSTABE.test(k) && (streng ? istDeutsch(k) : lang < 12 && FUELLWORT.test(k)) ? undefined : zahlen(v);
  };
  /**
   * Der Suchausdruck zu einem Muster. Eine Lücke, die das Englische nicht nennt, fasst nur, was dort hingehört: hinter einem Buchstaben die
   * Endung der Mehrzahl („Note{}“ sagt „notes“), sonst ein Hauptwort mit seinem Tätigkeitswort („Clips lassen“). Mehr nicht, sonst verschwände
   * Text.
   */
  const WORT = '((?:[A-Za-zÄÖÜäöüß]{1,24}(?: (?:[A-ZÄÖÜ][a-zäöüß]{1,24}|lässt|lassen|ist|sind|wird|werden|wurde|wurden|liegt|liegen|steht|stehen|bleibt|bleiben|passt|passen|fehlt|fehlen|geht|gehen))?)?)';
  const alsRegel = (m) => {
    const { stuecke, en } = m, da = m.nennt = new Set(); let k = 0; m.roh = new Set(m.name.flatMap((n, i) => (n ? [i] : [])));
    en.replace(/\{(!?)(\d*)\}/g, (_, r, n) => { const i = n ? n - 1 : k++; da.add(i); if (r) m.roh.add(i); });
    const neben = (i) => en.includes(`{${i}}{${i + 1}}`) || en.includes('{}{}'); // auch im Englischen Nachbarn: Dann ist gleich, wo die Grenze liegt
    return new RegExp(`^${stuecke.map((s, i) => heil(s) + (i === stuecke.length - 1 ? '' : m.name[i] ? '([^„“"]*?)' : da.has(i) ? (i && !s && !neben(i) ? '((?: ?[,.;:(–—·][^]*?)?)' : '([^]*?)') : /[A-Za-zÄÖÜäöüß]$/.test(s) ? '([a-zäöüß]{0,3})' : WORT)).join('')}$`);
  };
  const SATZGRENZE = /[.!?;:] |[–—·]/;
  const einzeln = (t) => {
    const g = genau.get(t);
    if (g !== undefined) return g;
    if (/\d/.test(t)) {
      const werte = [], m = mitZahl.get(t.replace(ZAHL, (z) => { werte.push(z); return '\u0001'; }))?.find((e) => e.fest.every(([i, z]) => werte[i] === z));
      if (m) return fuelle(m.en, m.luecken.map((i) => zahlen(werte[i])));
    }
    return passend(t, true);
  };
  /** Das erste Muster, das passt. `streng`: In seinen Lücken bleibt kein Deutsch übrig. Sonst darf dort ein deutscher Name stehen, aber kein halber Satz. */
  const passend = (t, streng) => {
    for (const m of muster) {
      if (!t.includes(m.anker)) continue;
      m.re ??= alsRegel(m);
      const f = m.re.exec(t);
      if (!f || m.laenge < 15 && f.slice(1).some((v, i) => !m.roh.has(i) && SATZGRENZE.test(v.trim()) && !genau.has(v.trim()))) continue; // „{} wählen“ ist kein ganzer Absatz
      const werte = f.slice(1).map((v, i) => (m.roh.has(i) || !m.nennt.has(i) ? v : einsatz(v, streng, m.laenge))); // ein Name bleibt
      if (!werte.includes(undefined)) return fuelle(m.en, werte);
    }
    return undefined;
  };
  /** Dazu jedes Wort, das nur auf der deutschen Seite des Wörterbuchs steht: Ein Stück mit „tauscht“ darin ist kein Name. */
  let nurDeutsch = null;
  const worte = (t) => t.replace(/\S*\.\w\S*/g, ' ').toLowerCase().match(/[a-zäöüß]{3,}/g) ?? []; // „stueck.projekt.json“ macht „Projekt“ nicht englisch
  // „in 3“ ist ein halbes „in 3 Spuren“; die übrigen stehen als Feldnamen auch in englischen Meldungen und gälten sonst als englisch.
  const NIE_ENGLISCH = /(?:^|\s)in \d|\b(?:nur|weg|mehr|immer|bleibt|bleiben|zeit|spuren|bereich|klang|takte?|noten|datei|ordner|gesichert|spielt|nichts|etwas|jede[rs]?)\b/i;
  const istDeutsch = (t) => {
    if (DEUTSCH.test(t) || NIE_ENGLISCH.test(t)) return true;
    if (!nurDeutsch) {
      nurDeutsch = new Set(); const auch = new Set();
      for (const [de, en] of Object.entries(buch)) {
        if (!en && /^[a-zäöüß]+$/.test(de) || /[{};=]|\/\/|\bvec\d/.test(de.replace(LUECKE, ''))) continue; // Kennungen und Programmtext sind kein Englisch
        for (const w of worte(en || de)) auch.add(w); if (en) for (const w of worte(de)) nurDeutsch.add(w);
      }
      for (const w of auch) nurDeutsch.delete(w);
    }
    return worte(t).some((w) => nurDeutsch.has(w));
  };
  /** Wie viele deutsche Wörter stehen noch da? */
  const rest = (t) => t.split(/\s+/).filter((w) => istDeutsch(w)).length;
  const GERAET = /^(Kerberos|Thanatos|Hypnos|Asphodelos|Charon|Lethe|Tantalos|Phlegethon|Empusa|Makaria|Threnos|Klotho|Misenos|Hekate|Tisiphone|Elpenor|Kokytos|Styx) (.+)$/;
  const TRENNER = /( · | \| | \/ | – | — | - |: |; |, |\. (?=[A-ZÄÖÜ„„\d])| \(|\))/;
  const klein = /^[a-zäöüß]/;
  /** Allein heißen sie etwas anderes: „auf“ am Schalter ist open, in „auf Kick“ on. */
  const FUEGWORT = /^(?:auf|zu|ab|vor|über|unter|aus|an|in|mit|nach|bei|von|bis|für|als|um|ohne|im|am|zum|zur|vom)$/;
  /** Was kein deutsches Wort trägt (Namen, Zahlen, schon Englisches), bleibt, wie es ist. */
  const fremd = (t) => (BUCHSTABE.test(t) && (genau.has(t) || istDeutsch(t)) ? undefined : zahlen(t));
  /**
   * Ein Satz, den der Code zusammengesetzt hat: erst am Stück, dann ohne Schlusszeichen, dann „etwas + festes Ende“ und „fester Anfang +
   * etwas“, zuletzt an den Trennzeichen, das längste bekannte Stück zuerst. `undefined`: Etwas daran kennt das Wörterbuch nicht.
   */
  const TIEFSTE = 8;
  let vergeblich = new Map(); // je Text auf dem Schirm: welches Stück in welcher Tiefe schon nichts ergab. So bleibt das Suchen kurz.
  const satz = (t, tiefe = 0) => {
    if ((vergeblich.get(t) ?? 99) <= tiefe) return undefined;
    const x = suche(t, tiefe); if (x === undefined) vergeblich.set(t, tiefe);
    return x;
  };
  /** „Übungskopie „“ + „Nacht“ geöffnet. …“. */
  const hinterName = (t, teil) => { const m = /^([^“"]*)([“"])([^]*)$/.exec(t); if (!m) return t; const x = m[3].trim() ? teil(m[3]) ?? teil(m[3].trimStart()) : ''; return x === undefined ? undefined : `${m[1]}”${m[3] && !/^\s/.test(x) && /^\s/.test(m[3]) ? ' ' : ''}${x}`; };
  const suche = (t, tiefe) => {
    const g = einzeln(t) ?? (/[.…:!?]$/.test(t) ? einzeln(t.slice(0, -1))?.concat(t.at(-1)) : undefined);
    if (g !== undefined || tiefe > TIEFSTE) return g;
    const m = GERAET.exec(t), rest = m && (genau.get(m[2]) ?? (istDeutsch(m[2]) ? undefined : zahlen(m[2])));
    if (rest !== undefined && rest !== null) return `${m[1]} ${rest}`;
    const teil = (s) => satz(s, tiefe + 1) ?? fremd(s);
    // Lange feste Enden und Anfänge gelten vor dem Trennen, kurze („ Spuren“) erst danach.
    const amRand = (lang) => {
      for (const [de, en] of dahinter) if (de.length > 11 === lang && t.length > de.length && t.endsWith(de)) { const x = teil(t.slice(0, -de.length)); if (x !== undefined) return x + en; }
      for (const [de, en] of davor) if (de.length > 11 === lang && t.length > de.length && t.startsWith(de)) { const x = de.endsWith('„') ? hinterName(t.slice(de.length), teil) : teil(t.slice(de.length)); if (x !== undefined) return en + x; }
      return undefined;
    };
    const rand = amRand(true); if (rand !== undefined) return rand;
    for (const [de, en] of [[' bis ', ' to '], [' und ', ' and '], [' oder ', ' or ']]) { // „C2 bis G4“, „Kick und Bass“
      const i = t.indexOf(de); if (i < 1) continue;
      const links = teil(t.slice(0, i)), rechts = links === undefined ? undefined : teil(t.slice(i + de.length));
      if (rechts !== undefined) return links + en + rechts;
    }
    const s = t.split(TRENNER);
    // Der Quelltext schreibt lange Sätze in Stücken (`'… liegt ein anderer Stand. ' + 'Deine Arbeit …'`): Das Zeichen dazwischen gehört zum linken oder zum rechten.
    for (let i = s.length - 2; i > 0; i -= 2) {
      const links = s.slice(0, i).join(''), rechts = s.slice(i + 1).join(''); if (!links) continue;
      const mit = einzeln(links + s[i].trimEnd()), x = mit === undefined ? einzeln(links) : mit.trimEnd(); if (x === undefined || x === '') continue;
      if (!rechts) return x + (mit === undefined ? s[i] : s[i].slice(s[i].trimEnd().length));
      const y = teil(rechts); if (y !== undefined) return x + (mit === undefined ? s[i] : s[i].slice(s[i].trimEnd().length)) + y;
      const z = mit === undefined ? satz(s[i].trimStart() + rechts, tiefe + 1) : undefined; if (z !== undefined) return x + (/^\s/.test(s[i]) ? ' ' : '') + z;
    }
    const z = /^([·–—|•,;:(„]\s*)([^]+)$/.exec(t), innen = z && satz(z[2], tiefe + 1);
    if (innen !== undefined && innen !== null) return z[1] + innen;
    for (let i = 1; i < s.length; i += 2) {
      const links = s.slice(0, i).join(''), rechts = s.slice(i + 1).join(''); if (!rechts) continue;
      const mit = einzeln(s[i].trimStart() + rechts), x = mit ?? einzeln(rechts); if (x === undefined || x === '') continue;
      const y = links ? teil(links) : ''; if (y !== undefined) return y + (mit === undefined ? s[i] : /^\s/.test(s[i]) ? ' ' : '') + x;
    }
    const kurz = amRand(false); if (kurz !== undefined) return kurz;
    // Zuletzt Wort für Wort: „Tom hoch“ + „Abklingen“. Nur, wenn jedes Stück bekannt ist oder kein Deutsch trägt.
    const w = t.split(' ');
    if (w.length > 1 && w.length < 7) for (let i = w.length - 1; i > 0; i -= 1) {
      const kopf = w.slice(0, i).join(' '), x = FUEGWORT.test(kopf) ? undefined : genau.get(kopf) ?? (i === 1 && !klein.test(kopf) && !istDeutsch(kopf) ? zahlen(kopf) : undefined); if (x === undefined) continue;
      const rest = w.slice(i).join(' '), y = BUCHSTABE.test(rest) ? satz(rest, TIEFSTE) : zahlen(rest); if (y !== undefined) return `${x} ${y !== rest && !BUCHSTABE.test(x) && /^[A-Z][a-z]/.test(y) ? y[0].toLowerCase() + y.slice(1) : y}`; // „3“ + „Notes“: klein
    }
    return undefined;
  };
  /** Mehrere Zeilen: Ein Hinweis hat je Zeile einen eigenen Satz, im HTML ist der Umbruch nur Schreibweise. Was am Stück im Wörterbuch steht, gilt. */
  const rechne = (roh) => {
    vergeblich = new Map();
    const zeilen = roh.split('\n');
    if (zeilen.filter((z) => z.trim()).length > 1 && zeilen.some((z) => BUCHSTABE.test(z) && satz(glatt(z)) === undefined)) { const am = einzeln(glatt(roh)); if (am !== undefined) return roh.match(/^\s*/)[0] + am + roh.match(/\s*$/)[0]; }
    return zeilen.map(zeileFuerZeile).join('\n');
  };
  const zeileFuerZeile = (zeile) => {
    const t = glatt(zeile);
    if (!t) return zeile;
    let en = satz(t);
    if (en === undefined && BUCHSTABE.test(t)) { // Dann eben, was geht: am Stück mit deutschem Rest oder Stück für Stück, je nachdem, was weniger übrig lässt.
      const s = t.split(TRENNER), am = passend(t, false); let traf = false;
      if (s.length > 1) { en = s.map((x, i) => { if (i % 2 || !x) return x; const y = satz(x, 2) ?? passend(x, false); if (y === undefined) return zahlen(x); traf = true; return y; }).join(''); if (!traf) en = undefined; }
      if (am !== undefined && (en === undefined || rest(am) <= rest(en))) en = am;
      if (api.fehlt && !englisch.has(t) && (en === undefined ? /[a-zäöüß]{3}/.test(t) : istDeutsch(en))) api.fehlt.set(t, (api.fehlt.get(t) ?? 0) + 1);
    }
    en ??= zahlen(t);
    return en === t ? zeile : zeile.match(/^\s*/)[0] + en + zeile.match(/\s*$/)[0];
  };
  /**
   * Laufende Anzeigen wechseln nur ihre Zahlen: „Takt 3 von 168 · 0,4 s“. Eine solche Form wird einmal übersetzt, mit Merkzahlen an den
   * Stellen, danach nur noch gefüllt. Die Eins zählt als eigenes Zeichen, denn an ihr hängt die Einzahl.
   */
  const formen = new Map(), MERKZAHL = /700(?:0[1-9]|1[0-2])/g;
  const gefuellt = (f, werte) => f.stuecke.reduce((a, s, i) => a + s + (i < f.folge.length ? zahlen(werte[f.folge[i]]) : ''), '');
  const geformt = (t) => {
    const werte = [], form = t.replace(ZAHL, (z) => { if (EINE.test(z)) return z; werte.push(z); return '\u0001'; });
    if (!werte.length || werte.length > 12 || api.fehlt || /[„"]/.test(t)) return rechne(t); // in Anführungszeichen stehen Namen, auch „Loop 127,5“
    let f = formen.get(form);
    if (f) return gefuellt(f, werte);
    const en = rechne(t);
    if (f === undefined) {
      let k = 0; const probe = rechne(t.replace(ZAHL, (z) => (EINE.test(z) ? z : String(70001 + k++))));
      f = { stuecke: probe.split(MERKZAHL), folge: (probe.match(MERKZAHL) ?? []).map((m) => m - 70001) };
      if (formen.size > 4000) formen.clear();
      formen.set(form, gefuellt(f, werte) === en ? f : null);
    }
    return en;
  };
  let vorrat = new Map();
  /** Der Text, wie er auf den Schirm gehört. Nur Ziffern und Zeichen: unverändert, ohne nachzusehen. */
  const raus = (v) => {
    const t = typeof v === 'string' ? v : String(v);
    let en = vorrat.get(t);
    if (en !== undefined) return en;
    if (!BUCHSTABE.test(t) && !/\d[.,]\d|\d[ \u00a0\u202f]%/.test(t)) return t;
    en = geformt(t).replace(/(\d)[ \u00a0\u202f]%/g, '$1%');
    if (vorrat.size > 20000) vorrat = new Map();
    vorrat.set(t, en);
    return en;
  };
  api.text = raus;
  api.suche = (t) => (t ? `${t} ${raus(t)}` : t); // zum Suchen in beiden Sprachen

  // ── Auf den Schirm, und deutsch zurück ─────────────────────────────────────────────────────────────────────────

  // `element.hadesName = true`, vor dem Beschriften gesetzt: Darin steht ein Name des Nutzers, ein Tracktitel zum Beispiel. Er bleibt, auch wenn
  // er wie ein deutsches Wort aussieht („Hell“ hieße sonst „Light“).
  const DE = Symbol('deutsch'), WERTE = Symbol('merkmale');
  const beschreibung = (p, n) => Object.getOwnPropertyDescriptor(p, n);
  const tausche = (p, n, neu) => { const alt = beschreibung(p, n); if (alt) Object.defineProperty(p, n, { ...alt, ...neu(alt) }); };
  const dDaten = beschreibung(CharacterData.prototype, 'data'), dText = beschreibung(Node.prototype, 'textContent');
  const roh = (k) => dDaten.get.call(k);
  /** Einen Textknoten beschriften; das Deutsche bleibt an ihm hängen, solange er so dasteht. */
  const schreibe = (k, v) => { const t = v == null ? '' : String(v), en = raus(t); dDaten.set.call(k, en); k[DE] = en === t ? undefined : [t, en]; };
  const lies = (k) => { const r = roh(k), m = k[DE]; return m && m[1] === r ? m[0] : r; };
  const OHNE = /^(?:STYLE|SCRIPT|TEXTAREA|CODE|TITLE)$/;

  tausche(CharacterData.prototype, 'data', (d) => ({ get() { return this.nodeType === 3 ? lies(this) : d.get.call(this); }, set(v) { if (this.nodeType === 3) schreibe(this, v); else d.set.call(this, v); } }));
  tausche(Node.prototype, 'nodeValue', (d) => ({ get() { return this.nodeType === 3 ? lies(this) : d.get.call(this); }, set(v) { if (this.nodeType === 3) schreibe(this, v); else d.set.call(this, v); } }));
  tausche(Node.prototype, 'textContent', (d) => ({
    get() {
      if (this.nodeType === 3) return lies(this);
      const k = this.firstChild;
      if (!k) return d.get.call(this);
      if (!k.nextSibling && k.nodeType === 3) return lies(k);
      if (this.nodeType !== 1 && this.nodeType !== 11) return d.get.call(this);
      let t = ''; const gang = document.createTreeWalker(this, 4); while (gang.nextNode()) t += lies(gang.currentNode);
      return t;
    },
    set(v) {
      if (this.nodeType === 3) { schreibe(this, v); return; }
      if (this.nodeType !== 1 || v == null || v === '' || this.hadesName || OHNE.test(this.tagName)) { d.set.call(this, v); return; }
      const t = String(v), en = raus(t);
      d.set.call(this, en);
      if (en !== t && this.firstChild) this.firstChild[DE] = [t, en];
    },
  }));
  const neu = document.createTextNode, knoten = (v) => { const k = neu.call(document, ''); schreibe(k, v); return k; };
  Document.prototype.createTextNode = function createTextNode(v) { const k = neu.call(this, ''); schreibe(k, v); return k; };
  for (const [p, namen] of [[Element.prototype, ['append', 'prepend', 'replaceChildren', 'before', 'after', 'replaceWith']], [DocumentFragment.prototype, ['append', 'prepend', 'replaceChildren']], [CharacterData.prototype, ['before', 'after', 'replaceWith']]]) {
    for (const n of namen) { const alt = p[n]; if (alt) p[n] = { [n](...a) { return alt.apply(this, this.hadesName ? a : a.map((x) => (x instanceof Node || (x && typeof x === 'object' && 'nodeType' in x) ? x : knoten(x)))); } }[n]; }
  }

  // Merkmale, die jemand liest oder hört.
  const MERKMALE = new Set(['title', 'aria-label', 'aria-description', 'aria-valuetext', 'aria-roledescription', 'placeholder', 'alt', 'label']);
  const setze = Element.prototype.setAttribute, hole = Element.prototype.getAttribute;
  const merke = (e, n, v) => { const t = String(v), en = e.hadesName === true ? t : raus(t); setze.call(e, n, en); if (en !== t) (e[WERTE] ??= {})[n] = [t, en]; else if (e[WERTE]) delete e[WERTE][n]; };
  const erinnere = (e, n) => { const r = hole.call(e, n), m = e[WERTE]?.[n]; return m && m[1] === r ? m[0] : r; };
  Element.prototype.setAttribute = function setAttribute(n, v) { if (MERKMALE.has(n)) merke(this, n, v); else setze.call(this, n, v); };
  Element.prototype.getAttribute = function getAttribute(n) { return MERKMALE.has(n) ? erinnere(this, n) : hole.call(this, n); };
  for (const [p, n, merkmal] of [[HTMLElement.prototype, 'title', 'title'], [Element.prototype, 'ariaLabel', 'aria-label'], [Element.prototype, 'ariaDescription', 'aria-description'], [Element.prototype, 'ariaValueText', 'aria-valuetext'],
    [HTMLInputElement.prototype, 'placeholder', 'placeholder'], [HTMLTextAreaElement.prototype, 'placeholder', 'placeholder'], [HTMLImageElement.prototype, 'alt', 'alt'], [HTMLOptGroupElement.prototype, 'label', 'label'], [HTMLOptionElement.prototype, 'label', 'label']]) {
    tausche(p, n, (d) => ({ get() { return hole.call(this, merkmal) === null ? d.get.call(this) : erinnere(this, merkmal); }, set(v) { if (v === null) d.set.call(this, v); else merke(this, merkmal, v); } }));
  }
  // Ein Feld mit einer Kommazahl zeigt sie mit Punkt, eines mit einem vergebenen Namen („Spur 3“) zeigt ihn englisch. Unberührt liest das Programm
  // sein Deutsch zurück; getippt gilt, was dasteht (jeder Leser nimmt Punkt und Komma).
  const VERGEBEN = /^(?:Spur|Muster|Gruppe|Abschnitt|Region|Marke|Szene) \d+$/, KOMMAZAHL = /^\s*[-−+]?\d+,\d+(?:\s?[a-zA-Zµ%°]+)?\s*$/;
  tausche(HTMLInputElement.prototype, 'value', (d) => ({
    get() { const r = d.get.call(this), m = this[DE]; return m && m[1] === r ? m[0] : r; },
    set(v) { const t = String(v ?? ''), en = this.type !== 'text' ? t : KOMMAZAHL.test(t) ? t.replace(',', '.') : VERGEBEN.test(t) ? raus(t) : t; d.set.call(this, v == null ? v : en); this[DE] = en === t ? undefined : [t, en]; },
  }));
  tausche(HTMLOptionElement.prototype, 'text', () => ({ get() { return this.textContent.replace(/\s+/g, ' ').trim(); }, set(v) { this.textContent = v; } }));
  window.Option = new Proxy(window.Option, { construct(t, a, n) { const o = Reflect.construct(t, a, n); if (a.length) o.textContent = a[0]; return o; } });
  tausche(Document.prototype, 'title', (d) => ({ set(v) { d.set.call(this, raus(v)); } }));
  for (const n of ['alert', 'confirm', 'prompt']) { const alt = window[n]; if (alt) window[n] = (t, ...r) => alt.call(window, t === undefined ? t : raus(t), ...r); }

  for (const p of [CanvasRenderingContext2D.prototype, window.OffscreenCanvasRenderingContext2D?.prototype]) {
    for (const n of p ? ['fillText', 'strokeText', 'measureText'] : []) { const alt = p[n]; p[n] = { [n](t, ...r) { return alt.call(this, raus(t), ...r); } }[n]; }
  }

  // ── Was schon dasteht: die Seite selbst, Vorlagen und eingesetztes HTML ───────────────────────────────────────

  /** `content: attr(data-wort)` zeigt ein Merkmal, an dem das Programm zugleich etwas erkennt: Es bleibt, daneben steht das englische. */
  const GEZEIGT = ['data-wort', 'data-ansage'];
  const zeige = (e, n) => { const v = hole.call(e, n); if (v === null) e.removeAttribute(`${n}-en`); else setze.call(e, `${n}-en`, raus(v)); };
  const uebernimm = (wurzel) => {
    const text = (k) => { if (!k[DE] && /[A-Za-zÄÖÜäöüß]|\d,\d/.test(roh(k)) && !k.parentNode?.hadesName && !OHNE.test(k.parentNode?.tagName ?? '')) schreibe(k, roh(k)); };
    const eins = (e) => {
      for (const n of MERKMALE) if (e.hasAttribute(n) && !e[WERTE]?.[n]) merke(e, n, hole.call(e, n));
      for (const n of GEZEIGT) if (e.hasAttribute(n)) zeige(e, n);
      if (e.tagName === 'TEMPLATE') uebernimm(e.content);
    };
    if (wurzel.nodeType === 3) { text(wurzel); return; }
    if (wurzel.nodeType === 1) eins(wurzel);
    const gang = document.createTreeWalker(wurzel, 5); // Elemente und Texte
    while (gang.nextNode()) { const k = gang.currentNode; if (k.nodeType === 3) text(k); else eins(k); }
  };
  tausche(Element.prototype, 'innerHTML', (d) => ({ set(v) { d.set.call(this, v); uebernimm(this); } }));
  const waechter = new MutationObserver((liste) => { for (const m of liste) { if (m.type === 'attributes') zeige(m.target, m.attributeName); else for (const k of m.addedNodes) if (k.isConnected) uebernimm(k); } });
  waechter.observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: GEZEIGT });
  // Steht die Seite, schreibt nur noch das Programm, und das geht durch die Stellen oben: Danach genügen die gezeigten Merkmale.
  document.addEventListener('DOMContentLoaded', () => {
    for (const m of waechter.takeRecords()) for (const k of m.addedNodes) if (k.isConnected) uebernimm(k);
    waechter.disconnect();
    const titel = document.title; if (raus(titel) !== titel) document.title = titel; // der Titel aus dem HTML; spätere setzt das Programm
    const nur = new MutationObserver((liste) => { for (const m of liste) zeige(m.target, m.attributeName); });
    nur.observe(document, { subtree: true, attributes: true, attributeFilter: GEZEIGT });
    const l = document.createElement('link'); l.rel = 'stylesheet'; l.href = 'css/sprache-en.css'; document.head.append(l);
  });
})();
