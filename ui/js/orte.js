// Ein Fenster, drei Orte: Pult · Studio · Schnitt. Die Seite des Hauptfensters; der Schnitt antwortet in `schnitt-ort.js`.
import { ortRuhe } from './ort-ruhe.js';
import { ORTE, ortDerTaste, ortLage, SCHNITT_FENSTER, SCHNITT_SCHLOSS, SCHNITT_SITZUNG, zifferFrei } from './ort-regeln.js';
import { symbol } from './symbole.js';

const MERKMAL = 'data-schnitt-vorn';
/** So lange steht der Satz „im eigenen Fenster“ unter dem Reiter. */
const SATZ_MS = 6000;
/** So lange darf ein Schnittfenster brauchen, bis es sein Schloss hat, und so lange fehlt es, wenn es nur neu lädt. */
const FENSTER_DA_MS = 15000, FENSTER_FORT_MS = 1500;
const pause = (ms) => new Promise((weiter) => { setTimeout(weiter, ms); });
/** Wer eine Taste zuerst sieht (`ruesteOrte`). */
let tastenwache = null;

// ── Der Rahmen ─────────────────────────────────────────────────────────────────────────────────────────

/** Der Platz des Schnitts in dieser Seite. Er lädt, ruht und nimmt Aufträge an; wann er zu sehen ist, sagt `ruesteOrte`. */
export function ruesteSchnittRahmen(fenster) {
  const dok = fenster.document, platz = dok.getElementById('schnitt-ort'), block = dok.getElementById('ort-block');
  if (!platz || !block) return null;
  const satz = platz.querySelector('.schnitt-ort-satz'), noch = satz?.querySelector('button');
  let rahmen = null, bereit = false, vorn = dok.documentElement.hasAttribute(MERKMAL), auftraege = [], wunsch = () => {};

  // Der Block ist überall gleich breit. Die Schwellen dafür rechnet nur diese Seite (auch mit verstelltem Zoom, `pult-lupe.js`).
  const breite = () => { if (rahmen) rahmen.dataset.breite = String(block.offsetWidth); };
  if (typeof fenster.ResizeObserver === 'function') new fenster.ResizeObserver(breite).observe(block);

  const r = {
    lade(anker = '') {
      if (rahmen) return rahmen;
      bereit = false;
      rahmen = dok.createElement('iframe');
      rahmen.id = 'schnitt-rahmen';
      // Kein `title`: Die Hinweisblase läse ihn vor, solange der Zeiger über dem Schnitt steht (`hinweisblase.js`).
      rahmen.setAttribute('aria-label', 'Schnitt');
      rahmen.toggleAttribute('data-ruht', !vorn);
      breite();
      rahmen.addEventListener('hadesort', (e) => {
        if (!e.detail?.bereit) { wunsch(e.detail ?? {}); return; }
        bereit = true;
        if (vorn) r.fokus();
        for (const auftrag of auftraege.splice(0)) r.auftrag(auftrag);
      });
      rahmen.addEventListener('load', () => {
        let da = false;
        try { da = rahmen.contentDocument.documentElement.hasAttribute('data-schnitt'); } catch { /* die Fehlerseite des Browsers */ }
        if (satz) satz.hidden = da;
      });
      rahmen.src = `schnitt.html${anker}`;
      platz.append(rahmen);
      return rahmen;
    },
    /** Räumt ihn. */
    entlade() { rahmen?.remove(); rahmen = null; bereit = false; auftraege = []; if (satz) satz.hidden = true; },
    geladen: () => !!rahmen,
    fenster: () => rahmen?.contentWindow ?? null,
    /** Zeigt ihn oder legt ihn schlafen; wer ihn sehen will, lädt ihn. */
    zeige(ja) { vorn = ja; if (ja) r.lade(); rahmen?.toggleAttribute('data-ruht', !ja); },
    fokus() { rahmen?.contentWindow?.focus(); },
    /** Ein Auftrag an den Schnitt; lädt er noch, wartet der Auftrag. */
    auftrag(was) { if (bereit) schickeAuftrag(rahmen.contentWindow, was); else auftraege.push(was); },
    beiWunsch(fn) { wunsch = fn; },
  };
  noch?.addEventListener('click', () => { r.entlade(); r.lade(); });
  // Der Start führt in den Schnitt: Er lädt gleich, noch bevor Pult und Studio darunter gebaut sind.
  if (vorn) r.lade(fenster.location.hash === '#schnitt-einstieg' ? fenster.location.hash : '');
  return r;
}

/** Ein Auftrag an ein Schnittfenster, im Rahmen oder allein: `{ einstellung: { ziel, suche } }`, `{ einstieg: true }`, `{ schliesse: true }`. */
function schickeAuftrag(ziel, was) { ziel?.dispatchEvent(new ziel.CustomEvent('hadesschnitt', { detail: was })); }

/** Dieselben Aufträge in der Adresse, für ein Fenster, das erst aufgeht. */
function schnittSeite(fenster, was = {}) {
  const url = new URL('schnitt.html', fenster.location.href);
  if (was.einstellung) { url.searchParams.set('einstZiel', was.einstellung.ziel); url.searchParams.set('einstSuche', was.einstellung.suche); }
  if (was.einstieg) url.hash = 'schnitt-einstieg';
  return url.href;
}

// ── Der Schnitt im eigenen Fenster ─────────────────────────────────────────────────────────────────────

/** Weiß, ob der Schnitt gerade allein steht. */
function ruesteSchnittFenster(fenster, beiWechsel) {
  const schloesser = fenster.navigator?.locks;
  let hier = null, da = false, wache = 0;
  const haelt = async () => (await schloesser.query()).held.some((s) => s.name === SCHNITT_SCHLOSS);
  const setze = (ja) => { if (!ja) hier = null; if (ja === da) return; da = ja; beiWechsel(ja); };

  /** Wartet, bis das Fenster zugeht: Dann wird sein Schloss frei. */
  async function beobachte(neu) {
    const meine = ++wache;
    if (!schloesser?.query) { while (hier && !hier.closed) await pause(700); if (meine === wache) setze(false); return; }
    for (const bis = performance.now() + FENSTER_DA_MS; neu && meine === wache && !hier?.closed && !await haelt() && performance.now() < bis;) await pause(200);
    while (meine === wache && await haelt()) {
      await schloesser.request(SCHNITT_SCHLOSS, () => {});
      // Lädt es nur neu, ist das Schloss gleich wieder vergeben.
      if (meine === wache && !hier?.closed) await pause(FENSTER_FORT_MS);
    }
    if (meine === wache) setze(false);
  }
  if (schloesser?.query) void haelt().then((ja) => { if (ja && !da) { setze(true); void beobachte(false); } }).catch(() => {});

  return {
    da: () => da,
    fenster: () => (hier && !hier.closed ? hier : null),
    /** Öffnet es leer; `null`: Der Browser hat es blockiert. */
    oeffne() {
      hier = fenster.open('', SCHNITT_FENSTER, 'popup=yes,width=1200,height=760');
      if (hier) { setze(true); void beobachte(true); }
      return hier;
    },
    /** Holt es nach vorn. Nach F5 hier findet es der Name wieder; ein leeres, das er stattdessen öffnet, geht gleich zu. */
    zeige() {
      if (!hier || hier.closed) {
        const gefunden = fenster.open('', SCHNITT_FENSTER);
        let leer = true;
        try { leer = !gefunden || gefunden.location.href === 'about:blank'; } catch { /* kein eigenes */ }
        if (leer) { gefunden?.close(); return false; }
        hier = gefunden;
      }
      hier.focus();
      return true;
    },
    /** Es kommt zurück: warten, bis es zu ist, dann gehört sein Verlauf dem Rahmen. */
    async vorbei() {
      wache += 1;
      if (schloesser?.request) await Promise.race([schloesser.request(SCHNITT_SCHLOSS, () => {}), pause(3000)]);
      setze(false);
    },
  };
}

// ── Der Wechsel ────────────────────────────────────────────────────────────────────────────────────────

/**
 * @param {object} haken
 * @param {Window} haken.fenster
 * @param {{offen: () => boolean, betreten: (lage?: object|null) => boolean, verlassen: () => boolean, fokus: (ziel?: any) => void}} haken.studio
 * @param {{lies: () => object, stelleHer: (lage: object) => void, nachOben: () => void}} haken.pult die Lage des Pults (`arbeitsbereich.js`)
 * @param {boolean} haken.beginntImSchnitt die Seite beginnt mit dem Schnitt vorn (`schnittBeimLaden`)
 * @param {() => boolean} haken.gesperrt eine Ebene liegt über allem (Einstellungen, Kürzelkarte, ein Dialog)
 * @param {(ort: string, vorher: string|null) => void} haken.beiWechsel nach jedem Wechsel, auch wenn das Studio auf anderem Weg auf- oder
 *   zuging, und einmal beim Aufbau (`vorher` ist dann `null`)
 * @param {(wahl: object) => void} haken.einstellungen öffnet die Einstellungsseite des Pults
 * @param {() => void} [haken.beiFenster] der Mensch ging in das eigene Fenster des Schnitts
 */
export function ruesteOrte({ fenster, studio, pult, beginntImSchnitt = false, gesperrt, beiWechsel, einstellungen, beiFenster = () => {}, rahmen = schnittRahmen, ruhe = ortRuhe }) {
  const dok = fenster.document, wurzel = dok.documentElement, block = dok.getElementById('ort-block');
  const knoepfe = new Map([['pult', dok.getElementById('ort-pult')], ['studio', dok.getElementById('sequenzer-knopf')], ['schnitt', dok.getElementById('schnitt-knopf')]]);
  /** Im Fenster einer einzelnen Karte gibt es keinen Rahmen: Dort öffnet der Schnitt sein eigenes. */
  const einzeln = () => !!dok.body.dataset.einzelfenster;
  const frueh = ORTE.includes(wurzel.dataset.ortWunsch) ? wurzel.dataset.ortWunsch : null;
  delete wurzel.dataset.ortWunsch;
  let vorn = !!rahmen && !einzeln() && (frueh ? frueh === 'schnitt' : beginntImSchnitt);
  /** Wie es unter dem Schnitt aussah: die Lage des Pults, der Fokus im Studio, und wohin „Zurück“ aus einer Einstellung führt. */
  let lage = null, studioFokus = null, heim = null, zuletzt = null;

  const lageJetzt = () => ortLage({ schnittVorn: vorn, studioOffen: studio.offen() });

  // Unter dem Schnitt gibt es für Tabulator und Vorleser nichts. Zwei Wachen am Rand führen den Tabulator zurück in Block und Schnitt.
  const wachen = rahmen && block ? ['davor', 'danach'].map((wo) => {
    const wache = dok.createElement('span');
    wache.className = 'ort-wache'; wache.tabIndex = 0; wache.hidden = true;
    wache.addEventListener('focus', () => { if (wo === 'davor') rahmen.fokus(); else knoepfe.get('pult')?.focus(); });
    return wache;
  }) : [];
  if (wachen.length) { block.before(wachen[0]); dok.getElementById('schnitt-ort').after(wachen[1]); }
  let verdeckt = [];
  function decke(ja) {
    for (const wache of wachen) wache.hidden = !ja;
    if (ja) verdeckt = [...dok.querySelectorAll('body > :not(.ort-block, .schnitt-ort, .ort-schild, .ort-wache, .hinweisblase, script, [aria-hidden])')];
    for (const teil of verdeckt) { teil.toggleAttribute('data-unter-schnitt', ja); if (ja) teil.setAttribute('aria-hidden', 'true'); else teil.removeAttribute('aria-hidden'); }
    if (!ja) verdeckt = [];
  }

  /** Stellt, was man sieht und wer ruht. */
  function stelle() {
    // „kommt“ hat das Skript im Kopf der Seite gesetzt; ab hier steht es leer da.
    if (wurzel.getAttribute(MERKMAL) !== (vorn ? '' : null)) { if (vorn) wurzel.setAttribute(MERKMAL, ''); else wurzel.removeAttribute(MERKMAL); decke(vorn); }
    rahmen?.zeige(vorn);
    ruhe?.setze(vorn);
  }

  /** Dazu Reiter und Meldung: am Ende jedes Wechsels, und wenn das Studio auf anderem Weg auf- oder zugeht. */
  function melde() {
    stelle();
    const ort = lageJetzt().vorn;
    if (ort === zuletzt) return;
    const vorher = zuletzt;
    zuletzt = ort;
    for (const [name, knopf] of knoepfe) {
      if (name === ort) knopf?.setAttribute('aria-current', 'page'); else knopf?.removeAttribute('aria-current');
    }
    beiWechsel(ort, vorher);
  }

  function legeDavor() {
    if (studio.offen()) { studioFokus = dok.activeElement; lage = null; } else lage = pult.lies();
    vorn = true;
    melde();
    rahmen.fokus();
  }

  function nimmWeg(ziel) {
    vorn = false;
    // Erst wecken: Was darunter zeichnet, zeichnet im selben Bild mit. Gemeldet wird erst, wo man angekommen ist.
    stelle();
    const pultlage = lage;
    lage = heim = null;
    if (ziel === 'studio') { if (studio.offen()) studio.fokus(studioFokus); else studio.betreten(pultlage); }
    // Ein Notenentwurf hält das Studio offen (`verlassen`): Dann steht man dort, und es sagt, warum.
    else if (studio.offen()) { if (!studio.verlassen()) studio.fokus(studioFokus); }
    else if (pultlage) pult.stelleHer(pultlage);
    // Begann die Seite im Schnitt, gibt es nichts herzustellen; der Fokus verlässt nur den Rahmen.
    else dok.activeElement?.blur?.();
    studioFokus = null;
    melde();
  }

  /** Führt an einen Ort. */
  function zeige(ziel) {
    if (gesperrt()) return false;
    const hier = lageJetzt().vorn;
    if (ziel === 'schnitt' && (einzeln() || !rahmen || allein.da())) { zumFenster(); return false; }
    if (ziel === hier) { if (ziel === 'pult') pult.nachOben(); return false; }
    if (ziel === 'schnitt') legeDavor();
    else if (vorn) nimmWeg(ziel);
    else if (ziel === 'studio') studio.betreten();
    else studio.verlassen();
    return true;
  }

  // ── Das eigene Fenster ──
  const schild = dok.createElement('p'), hierher = dok.createElement('button');
  let schildUhr = 0;
  schild.className = 'ort-schild'; schild.hidden = true; schild.setAttribute('role', 'status');
  hierher.type = 'button'; hierher.className = 'knopf knopf-schmal'; hierher.textContent = 'Hierher holen';
  schild.append(dok.createElement('span'), hierher);
  block?.after(schild);
  /** Ein Satz unter dem Reiter, mit dem Weg zurück, solange der Schnitt woanders steht. */
  function sage(satz, mitWeg = true) {
    clearTimeout(schildUhr);
    schild.firstChild.textContent = satz; hierher.hidden = !mitWeg; schild.hidden = false;
    schildUhr = setTimeout(() => { schild.hidden = true; }, SATZ_MS);
  }
  hierher.addEventListener('click', () => holeZurueck());

  const allein = ruesteSchnittFenster(fenster, (ja) => {
    const knopf = knoepfe.get('schnitt');
    knopf?.toggleAttribute('data-draussen', ja);
    knopf?.setAttribute('aria-label', ja ? 'Schnitt, in eigenem Fenster' : 'Schnitt');
    knopf?.querySelector('svg.sym')?.replaceWith(symbol(ja ? 'herausloesen' : 'spuren', 14, dok));
    if (!ja) { schild.hidden = true; return; }
    // Zwei Schnitte an einem Arbeitsstand gibt es nie.
    rahmen?.entlade();
    if (vorn) nimmWeg(studio.offen() ? 'studio' : 'pult');
  });

  /** Holt sein Fenster nach vorn oder öffnet es, mit oder ohne Auftrag. */
  function zumFenster(auftrag = null) {
    if (allein.da()) {
      const gefunden = allein.zeige();
      sage(gefunden ? 'Der Schnitt steht in seinem eigenen Fenster.' : 'Der Schnitt steht in einem anderen Fenster.', gefunden);
      if (gefunden) beiFenster();
      if (gefunden && auftrag) schickeAuftrag(allein.fenster(), auftrag);
      return allein.fenster();
    }
    const neu = allein.oeffne();
    if (!neu) { sage('Der Browser hat das Fenster blockiert.', false); return null; }
    neu.location.replace(schnittSeite(fenster, auftrag ?? undefined));
    neu.focus();
    beiFenster();
    return neu;
  }

  /** Aus dem Reiter in ein eigenes Fenster. Der Stand zieht mit um: Mit dem Öffnen geht der Rahmen und sichert, dann liest das Fenster. */
  function loese() {
    const neu = allein.oeffne();
    if (!neu) { sage('Der Browser hat das Fenster blockiert.', false); return; }
    try {
      for (const name of SCHNITT_SITZUNG) {
        const wert = fenster.sessionStorage.getItem(name);
        if (wert === null) neu.sessionStorage.removeItem(name); else neu.sessionStorage.setItem(name, wert);
        fenster.sessionStorage.removeItem(name);
      }
    } catch { /* gesperrter Speicher: Es liest den gemeinsamen Stand */ }
    neu.location.replace(schnittSeite(fenster));
    neu.focus();
  }

  /** Zurück in den Reiter. Das Fenster schließt sich selbst; der Rahmen lädt, sobald es zu ist, und führt seinen Verlauf weiter. */
  async function holeZurueck() {
    schickeAuftrag(allein.fenster(), { schliesse: true });
    fenster.focus();
    await allein.vorbei();
    zeige('schnitt');
  }

  // ── Wünsche aus dem Schnitt ──
  function wunsch(w) {
    if (w.loesen) loese();
    else if (w.heim) nachHause();
    // Eine Einstellung des Pults, gefunden im Schnitt: dort zeigen, und wer die Seite schließt, steht wieder im Schnitt.
    else if (w.einstellung) { zeige('pult'); einstellungen({ ...w.einstellung, danach: () => zeige('schnitt') }); }
    else if (w.ort) zeige(w.ort);
  }
  rahmen?.beiWunsch(wunsch);
  // Aus dem eigenen Fenster kommt dasselbe als Nachricht.
  fenster.addEventListener('message', (e) => {
    if (e.origin !== fenster.location.origin || e.data?.type !== 'hadesort') return;
    if (e.data.andocken) void holeZurueck(); else wunsch(e.data);
  });
  /** „Zurück zur Einstellungssuche“. */
  function nachHause() {
    const wohin = heim ?? { ort: 'pult', wahl: {} };
    heim = null;
    if (vorn) nimmWeg(wohin.ort);
    einstellungen(wohin.wahl);
  }

  // ── Zeiger und Tasten ──
  let gedrueckt = null;
  block?.addEventListener('mousedown', (e) => e.preventDefault());
  for (const [ort, knopf] of knoepfe) {
    // Wie im Dock wechselt die Maus mit dem Drücken.
    knopf?.addEventListener('pointerdown', (e) => { gedrueckt = null; if (e.button === 0 && e.pointerType === 'mouse') { gedrueckt = ort; zeige(ort); } });
    knopf?.addEventListener('click', (e) => { const war = gedrueckt === ort && e.detail > 0; gedrueckt = null; if (!war) zeige(ort); });
    knopf?.addEventListener('pointerenter', () => { if (ort === 'schnitt' && rahmen && !einzeln() && !allein.da()) rahmen.lade(); });
  }
  const frei = zifferFrei(fenster);
  tastenwache = (e) => {
    const ort = frei ? ortDerTaste(e) : null;
    if (ort) { if (!modal(dok)) { e.preventDefault(); e.stopImmediatePropagation(); zeige(ort); } return; }
    if (!vorn) return;
    // Der Fokus steht hier, zu sehen ist der Schnitt (ein Klick neben die Reiter): Die Taste gehört ihm, außer an den Reitern selbst.
    if (e.target?.closest?.('#ort-block') && /^(?:Tab|Enter| |Arrow.*|Shift)$/.test(e.key)) return;
    const dort = rahmen.fenster(), ziel = dort?.document?.activeElement ?? dort?.document?.body;
    e.stopImmediatePropagation();
    if (!ziel) return;
    const kopie = new dort.KeyboardEvent('keydown', { key: e.key, code: e.code, ctrlKey: e.ctrlKey, shiftKey: e.shiftKey, altKey: e.altKey, metaKey: e.metaKey, repeat: e.repeat, bubbles: true, cancelable: true });
    ziel.dispatchEvent(kopie);
    if (kopie.defaultPrevented) e.preventDefault();
    rahmen.fokus();
  };

  // Das Studio geht auch auf anderem Weg auf und zu (Reiter unter dem Pult, Panelmenü, Blick).
  new fenster.MutationObserver(() => { if (!vorn) melde(); }).observe(wurzel, { attributes: true, attributeFilter: ['data-studio-offen'] });

  melde();
  if (frueh) {
    // Scheitert es, läuft die Seite trotzdem fertig durch.
    try { zeige(frueh); } catch (e) { fenster.reportError(e); }
    // Der Mausklick ließ den Fokus am Reiter: Dort drückte die Leertaste ihn noch einmal.
    if (dok.activeElement?.closest?.('#ort-block')) dok.activeElement.blur();
  }

  return {
    nachgeholt: !!frueh,
    vorn: () => lageJetzt().vorn,
    zeige,
    /**
     * Zeigt den Schnitt, im Reiter oder in seinem Fenster, gibt ihm einen Auftrag und gibt sein Fenster zurück (`null`: Es geht gerade nicht).
     * `zurueck`: „Zurück zur Einstellungssuche“ dort öffnet hier die Einstellungsseite so wieder.
     */
    imSchnitt(auftrag = null, zurueck = null) {
      if (gesperrt()) return null;
      const von = lageJetzt().vorn;
      heim = zurueck && { ort: von, wahl: zurueck };
      if (einzeln() || !rahmen || allein.da()) return zumFenster(auftrag);
      zeige('schnitt');
      if (auftrag) rahmen.auftrag(auftrag);
      return rahmen.fenster();
    },
    /** Lädt den Schnitt, bevor jemand ihn ruft. */
    waermeVor() { if (rahmen && !einzeln() && !allein.da()) rahmen.lade(); },
  };
}

/** Ein offener modaler Dialog gehört zur Fläche darunter. */
const modal = (dok) => { try { return dok.querySelector('dialog:modal') !== null; } catch { return dok.querySelector('dialog[open]') !== null; } };

const imBrowser = typeof document !== 'undefined' && typeof window !== 'undefined' && window.document === document && typeof document.getElementById === 'function';
/** Der Rahmen dieser Seite, gebaut, sobald sie gelesen ist; ohne Platz dafür (Schnitt, Proben) `null`. */
export const schnittRahmen = imBrowser ? ruesteSchnittRahmen(window) : null;
/** Wer eine Taste zuerst bekommt: die Orte, dann der Ort, den man sieht. */
export const tasteZuerst = (e) => tastenwache?.(e);
// Angemeldet, bevor ein anderes Modul am Fenster hört: Unter dem Schnitt erfährt kein Tastenfänger des Studios von einer Taste.
if (imBrowser) window.addEventListener('keydown', tasteZuerst, true);

let dieOrte = null;
/** Die Orte dieser Seite, für Wege aus einem Modul heraus („Schnitt öffnen“ im Studio). Vor dem Aufbau und in Proben `null`. */
export const orteDerSeite = () => dieOrte;
export function setzeOrte(orte) { dieOrte = orte; return orte; }
