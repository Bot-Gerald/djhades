// Grafikfehler bleiben lokal; Transport und Dokumentzustand kennen diesen Kern nicht.
export class Grafikfehler extends Error {
  constructor(text, status = 0, diagnoseId = null) {
    super(text);
    this.status = status;
    this.diagnoseId = diagnoseId;
  }
}

/** Fehlertext und Enginekennung bleiben zusammen. Zeitlimit gilt auch beim Lesen des Bodys. */
export async function grafikAntwort(url, { signal, ...optionen } = {}) {
  const begrenzt = AbortSignal.timeout(10_000);
  const antwort = await fetch(url, { ...optionen, cache: 'no-cache',
    signal: signal ? AbortSignal.any([signal, begrenzt]) : begrenzt });
  if (!antwort.ok) {
    const text = (await antwort.text()).slice(0, 300);
    throw new Grafikfehler(text || `Grafik nicht abrufbar: HTTP ${antwort.status}`,
      antwort.status, antwort.headers.get('x-hades-diagnose-id'));
  }
  return antwort;
}

/** Vier aktive Bodies, davon hoechstens eine Hintergrundarbeit. Sichtbares geht zuerst. */
export class Abrufband {
  constructor(limit = 4) { this.limit = limit; this.aktiv = 0; this.hintergrund = 0; this.wartend = []; }
  hole(arbeit, { signal, gilt = () => true, prioritaet = 0 } = {}) {
    return new Promise((gut, falsch) => {
      const auftrag = { arbeit, signal, gilt, prioritaet, gut, falsch };
      const abbrechen = () => {
        const i = this.wartend.indexOf(auftrag);
        if (i >= 0) { this.wartend.splice(i, 1); falsch(new DOMException('Grafikauftrag verworfen', 'AbortError')); }
      };
      auftrag.abbauen = () => signal?.removeEventListener('abort', abbrechen);
      signal?.addEventListener('abort', abbrechen, { once: true });
      this.wartend.push(auftrag);
      // Ein Zeichendurchgang kann zuerst Uebersichten und danach sichtbare Details anmelden.
      queueMicrotask(() => this.pumpe());
    });
  }
  pumpe() {
    this.wartend.sort((a, b) => a.prioritaet - b.prioritaet);
    for (let i = 0; i < this.wartend.length;) {
      const a = this.wartend[i];
      if (a.signal?.aborted || !a.gilt()) {
        this.wartend.splice(i, 1); a.abbauen();
        a.falsch(new DOMException('Grafikauftrag verworfen', 'AbortError')); continue;
      }
      if (this.aktiv >= this.limit) break;
      if (a.prioritaet > 0 && this.hintergrund >= 1) { i++; continue; }
      this.wartend.splice(i, 1); a.abbauen(); this.aktiv++;
      if (a.prioritaet > 0) this.hintergrund++;
      Promise.resolve().then(a.arbeit).then(a.gut, a.falsch).finally(() => {
        this.aktiv--; if (a.prioritaet > 0) this.hintergrund--; this.pumpe();
      });
    }
  }
}
export const grafikBand = new Abrufband();

/** Jede neue Generation bricht die alte ab; selbst ignorierte Abbrueche koennen nichts publizieren. */
export class Ladelauf {
  constructor(melden = () => {}, { versuche = 3, pause = 700 } = {}) {
    this.melden = melden; this.max = versuche; this.pause = pause;
    this.nummer = 0; this.zustand = { art: 'leer', versuch: 0, max: this.max };
  }
  stop() { this.nummer++; this.controller?.abort(); clearTimeout(this.timer); }
  setzen(art, versuch, fehler = null) {
    this.zustand = { art, versuch, max: this.max, fehler }; this.melden(this.zustand);
  }
  start(arbeit, uebernehmen, gilt = () => true) {
    this.stop(); const nr = this.nummer;
    this.controller = new AbortController(); const signal = this.controller.signal;
    const aktuell = () => nr === this.nummer && !signal.aborted && gilt();
    const versuchen = async (versuch) => {
      if (!aktuell()) return;
      this.setzen('laden', versuch);
      try {
        const daten = await arbeit(signal, aktuell);
        if (!aktuell()) return;
        uebernehmen(daten);
        if (aktuell()) this.setzen('fertig', versuch);
      } catch (fehler) {
        if (!aktuell()) return;
        this.setzen(versuch < this.max ? 'warten' : 'fehler', versuch, fehler);
        if (versuch < this.max) this.timer = setTimeout(() => versuchen(versuch + 1), this.pause * versuch);
      }
    };
    void versuchen(1);
  }
}

export function ladeText(s, name = 'Wellenform') {
  if (!s || s.art === 'leer' || s.art === 'fertig') return '';
  const versuch = `Versuch ${s.versuch}/${s.max}`;
  if (s.art === 'laden') return `${name} wird vorbereitet · ${versuch}`;
  const id = s.fehler?.diagnoseId ? ` · Diagnose-ID ${s.fehler.diagnoseId}` : ' · keine Engine-Antwort mit Diagnose-ID';
  const grund = s.fehler?.name === 'TimeoutError' ? 'Zeitlimit beim Laden (10 s)' : s.fehler?.message || 'Laden fehlgeschlagen';
  return `${name} · ${versuch}${id} · ${grund}`
    + (s.art === 'warten' ? ' · Wiederholung folgt' : '');
}

/** Eigene, tastaturbedienbare Zeile an der Grafik; greift keine Transportereignisse ab. */
export class Ladeanzeige {
  constructor(wurzel, erneut, name = 'Wellenform', { ladenNachMs = 0 } = {}) {
    this.name = name;
    this.ladenNachMs = ladenNachMs; this.aufschub = null; this.aufgeschoben = null;
    this.element = document.createElement('div'); this.element.className = 'grafik-ladezustand';
    this.text = document.createElement('span'); this.text.setAttribute('role', 'status');
    this.knopf = document.createElement('button'); this.knopf.type = 'button';
    this.knopf.textContent = 'Erneut laden';
    for (const ereignis of ['pointerdown', 'keydown', 'keyup']) this.knopf.addEventListener(ereignis, e => e.stopPropagation());
    this.knopf.addEventListener('click', e => { e.stopPropagation(); erneut(); });
    this.element.append(this.text, this.knopf); wurzel.append(this.element); this.zeige(null);
  }
  zeige(s) {
    if (s?.art === 'laden' && this.ladenNachMs > 0 && this.element.hidden) {
      this.aufgeschoben = s;
      this.aufschub ??= setTimeout(() => { this.aufschub = null; this.setze(this.aufgeschoben); }, this.ladenNachMs);
      return;
    }
    if (this.aufschub !== null) { clearTimeout(this.aufschub); this.aufschub = null; }
    this.setze(s);
  }
  setze(s) {
    const text = ladeText(s, this.name);
    if (text === this.letzterText && s?.art === this.letzteArt) return;
    this.letzterText = text; this.letzteArt = s?.art;
    this.element.hidden = !text; this.element.dataset.art = s?.art || 'leer';
    this.text.textContent = text; this.text.title = text;
    this.knopf.hidden = s?.art !== 'fehler';
  }
}
