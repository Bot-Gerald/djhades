// Das Klang-Menü am Musterknopf des Studios: eigener Klang an oder aus, den Klang eines anderen Musters
// übernehmen, den Klang dieses Musters an alle geben. Jede Wahl ist eine Tat und damit ein Rückgängig-Schritt —
// „an alle“ als eine Projekttransaktion (`projektTransaktion`, eine Historiengrenze).
import { eigenerKlang, musterNummer } from './geraet-musterklang.js';
import { bpmVon, tempoText, tempoZiel, zustandVon } from './muster-tempo.js';
import { symbol } from './symbole.js';

/**
 * Was das Menü für das Muster `musterId` anbietet, ohne DOM. Zurück: `{ nr, eigen, gesperrt, schalter, von, anAlle }`
 * mit den Rümpfen der Taten (`schalter` an oder aus, `von` je anderem Muster, `anAlle` als Transaktion). `gesperrt`
 * nennt den Grund, wenn nichts geht (kein Gerät, kein Muster des globalen Sequenzers).
 */
export function musterKlangWahl(projekt, musterId) {
  const ids = projekt?.globalSequencer?.state?.patternIds ?? [];
  const nr = musterNummer(projekt, musterId);
  const eigen = !!eigenerKlang(projekt, musterId);
  const geraete = projekt?.extensions?.beatgeraete?.liste ?? [];
  const gesperrt = !nr ? 'Klang je Muster gibt es nur im globalen Sequenzer.'
    : !geraete.length ? 'Kein Beatgerät im Projekt: Klang je Muster gilt für Gerätespuren.' : null;
  const schalter = eigen ? { tat: 'musterKlang', muster: musterId, aus: true } : { tat: 'musterKlang', muster: musterId, an: true };
  const von = ids.map((id, i) => ({ nr: i + 1, muster: id, eigen: !!eigenerKlang(projekt, id),
    rumpf: id === musterId ? null : { tat: 'musterKlang', muster: musterId, von: id } }));
  const andere = ids.filter((id) => id !== musterId);
  const operationen = [
    ...(eigen ? [] : [{ aktion: 'musterKlang', muster: musterId, an: true }]),
    ...andere.map((id) => ({ aktion: 'musterKlang', muster: id, von: musterId })),
  ];
  const anAlle = andere.length ? { tat: 'projektTransaktion', titel: `Klang von Muster ${nr} an alle Muster`, operationen } : null;
  return { nr, eigen, gesperrt, schalter, von, anAlle };
}

/**
 * Was das Menü zum Tempo des Musters `musterId` sagt, ohne DOM: `{ nr, an, zahl, satz }`, `zahl` das Tempo, in dem es
 * spielt; `null`, wenn dieser Sequenzer (`besitzer`: `global` oder der Buchstabe eines Decks) es nicht führt. Anders als
 * der Klang geht das Tempo auch an einem Deck und ohne Beatgerät.
 */
export function musterTempoWahl(projekt, besitzer, musterId) {
  const z = zustandVon(projekt, besitzer), nr = (z?.patternIds?.indexOf(musterId) ?? -1) + 1;
  if (!nr) return null;
  const an = tempoZiel(projekt, musterId) !== null, zahl = tempoText(bpmVon(projekt, besitzer, musterId));
  return { nr, an, zahl, satz: an ? `Eigenes Tempo aus: Muster ${nr} spielt wieder im Tempo des Stücks, ${tempoText(z.tempoBpm)} BPM`
    : `Eigenes Tempo an: Muster ${nr} behält ${zahl} BPM, und das Tempofeld stellt dann nur dieses Muster` };
}

let zaehler = 0;

/**
 * Das Menü als Popover im Studio. `projekt()` liefert den Stand, `tat(rumpf)` schreibt (Promise; der Schreibweg des
 * Studios), `beiFehler(satz)` zeigt eine Absage. `adresse()` nennt den Sequenzer, dessen Muster gezeigt sind,
 * `tempo(muster, an)` gibt dem Muster ein eigenes Tempo oder nimmt es ihm; ohne sie fehlt der Eintrag.
 * @param {{ wirt: HTMLElement, projekt: () => object, tat: (rumpf: object) => Promise<any>, beiFehler?: (satz: string) => void,
 *   adresse?: () => string|null, tempo?: (muster: string, an: boolean) => Promise<any> }} o
 */
export function erstelleMusterKlangMenue({ wirt, projekt, tat, beiFehler = () => {}, adresse = () => 'global', tempo = null }) {
  const nr = ++zaehler;
  const ac = new AbortController();
  const s = { signal: ac.signal };
  const menue = document.createElement('div');
  menue.className = 'seq-klangmenue';
  menue.id = `seq-klangmenue-${nr}`;
  menue.setAttribute('role', 'menu');
  menue.hidden = true;
  wirt.append(menue);
  let ausloeser = null;

  function schliesse({ fokus = true } = {}) {
    if (menue.hidden) return;
    menue.hidden = true;
    menue.replaceChildren();
    ausloeser?.setAttribute?.('aria-expanded', 'false');
    if (fokus && ausloeser?.isConnected) ausloeser.focus({ preventScroll: true });
  }

  function knopf(klasse, beschriftung, inhalt, wirkung, rolle = 'menuitem') {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = klasse;
    b.setAttribute('role', rolle);
    b.setAttribute('aria-label', beschriftung);
    b.title = beschriftung;
    b.append(...inhalt);
    b.addEventListener('click', () => {
      if (b.getAttribute('aria-disabled') === 'true') return;
      schliesse();
      Promise.resolve().then(wirkung).catch((e) => beiFehler(e?.message ?? String(e)));
    });
    return b;
  }

  function wort(text, klasse = 'seq-klangmenue-wort') {
    const w = document.createElement('span');
    w.className = klasse;
    w.textContent = text;
    return w;
  }

  function schalterMitHaken(an, beschriftung, inhalt, wirkung) {
    const marke = document.createElement('span');
    marke.className = 'seq-klangmenue-haken';
    marke.setAttribute('aria-hidden', 'true');
    if (an) marke.append(symbol('haken', 14));
    const b = knopf('seq-klangmenue-eintrag seq-klangmenue-schalter', beschriftung, [marke, ...inhalt], wirkung, 'menuitemcheckbox');
    b.setAttribute('aria-checked', String(an));
    return b;
  }

  /** Öffnet das Menü für das Muster `musterId` am Knopf `an` (oder am Zeiger `x`, `y`). */
  function oeffne(an, musterId, { x = null, y = null } = {}) {
    ausloeser = an;
    const w = musterKlangWahl(projekt(), musterId);
    const t = tempo ? musterTempoWahl(projekt(), adresse(), musterId) : null;
    const nummer = w.nr ?? t?.nr ?? '?';
    menue.replaceChildren();
    const kopf = document.createElement('div');
    kopf.className = 'seq-klangmenue-kopf';
    kopf.append(symbol('musterklang', 16), wort(`Muster ${nummer} · Klang`));
    menue.setAttribute('aria-label', `Klang${t ? ' und Tempo' : ''} von Muster ${nummer}`);
    menue.append(kopf);
    const sperren = (b) => {
      if (!w.gesperrt) return b;
      b.setAttribute('aria-disabled', 'true');
      b.title = w.gesperrt;
      b.setAttribute('aria-description', w.gesperrt);
      return b;
    };
    // Eigener Klang an/aus: ein Schalter mit Haken.
    menue.append(sperren(schalterMitHaken(w.eigen,
      w.eigen ? `Eigener Klang aus: Muster ${w.nr} klingt wieder im Grundklang` : `Eigener Klang an: Muster ${w.nr} bekommt eine Kopie des Grundklangs`,
      [wort('Eigener Klang')], () => tat(w.schalter))));
    // Übernehmen von: eine Ziffer je anderem Muster; ein Punkt zeigt, welches einen eigenen Klang trägt.
    const zeile = document.createElement('div');
    zeile.className = 'seq-klangmenue-von';
    zeile.setAttribute('role', 'group');
    zeile.setAttribute('aria-label', 'Klang übernehmen von');
    zeile.append(wort('von', 'seq-klangmenue-vonwort'));
    for (const v of w.von) {
      if (!v.rumpf) continue;
      const ziffer = wort(String(v.nr), 'seq-klangmenue-ziffer');
      const b = knopf('seq-klangmenue-nr', `Klang von Muster ${v.nr} übernehmen${v.eigen ? ' (eigener Klang)' : ' (Grundklang)'}`,
        [ziffer], () => tat(v.rumpf));
      b.dataset.eigen = String(v.eigen);
      zeile.append(sperren(b));
    }
    menue.append(zeile);
    // An alle geben: das Symbol Kopie.
    if (w.anAlle) {
      menue.append(sperren(knopf('seq-klangmenue-eintrag', `Klang von Muster ${w.nr} an alle Muster geben (ein Rückgängig-Schritt)`,
        [symbol('kopie', 14), wort('An alle Muster')], () => tat(w.anAlle))));
    }
    // Eigenes Tempo an/aus: derselbe Schalter, dahinter die Zahl. Er gehört nicht zum Klang und steht für sich.
    if (t) {
      const teil = document.createElement('div');
      teil.className = 'seq-klangmenue-teil';
      teil.setAttribute('role', 'group');
      teil.setAttribute('aria-label', 'Tempo');
      teil.append(schalterMitHaken(t.an, t.satz, [wort('Eigenes Tempo'), wort(t.zahl, 'seq-klangmenue-wert')], () => tempo(musterId, !t.an)));
      menue.append(teil);
    }
    menue.hidden = false;
    an?.setAttribute?.('aria-haspopup', 'menu');
    an?.setAttribute?.('aria-expanded', 'true');
    an?.setAttribute?.('aria-controls', menue.id);
    // Lage: unter dem Knopf (oder am Zeiger), im Fenster gehalten.
    const r = an?.getBoundingClientRect?.() ?? { left: 0, bottom: 0, top: 0 };
    const m = menue.getBoundingClientRect();
    const links = Math.max(4, Math.min(x ?? r.left, window.innerWidth - m.width - 4));
    let oben = y ?? r.bottom + 4;
    if (oben + m.height > window.innerHeight - 4) oben = Math.max(4, (y ?? r.top) - m.height - 4);
    menue.style.left = `${Math.round(links)}px`;
    menue.style.top = `${Math.round(oben)}px`;
    menue.querySelector('button')?.focus({ preventScroll: true });
  }

  menue.addEventListener('keydown', (e) => {
    const knoepfe = [...menue.querySelectorAll('button')];
    const i = knoepfe.indexOf(document.activeElement);
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); schliesse(); return; }
    if (['ArrowDown', 'ArrowRight', 'ArrowUp', 'ArrowLeft'].includes(e.key)) {
      e.preventDefault();
      e.stopPropagation();
      const schritt = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : -1;
      knoepfe[(i + schritt + knoepfe.length) % knoepfe.length]?.focus({ preventScroll: true });
    } else if (e.key === 'Tab') schliesse({ fokus: false });
  }, s);
  document.addEventListener('pointerdown', (e) => {
    if (!menue.hidden && !menue.contains(e.target)) schliesse({ fokus: false });
  }, { signal: ac.signal, capture: true });

  return {
    element: menue,
    oeffne,
    schliesse,
    offen: () => !menue.hidden,
    zerstoere() { ac.abort(); menue.remove(); },
  };
}
