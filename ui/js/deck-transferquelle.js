/**
 * Herkunft eines übertragenen Decks.
 *
 * Eine kleine Plakette in der Analysezeile des Deckkopfs — nur auf einem Deck, das
 * eine Sequenzer-Übergabe trägt. Ein Klick öffnet die Herkunft.
 */
import { token as sitzungstoken } from './websocket.js';
import { SEQ_TRANSFER_TROCKEN, erstelleSeqTransfer } from './seq-transfer.js';

const RUECKFRAGE_MS = 5000;
const MODI = { 'live-verbinden': 'Live', momentaufnahme: 'Loop', 'fest-rendern': 'Fest', 'projekt-binden': 'Projekt' };

/** Kurz- und Langtext der Plakette; `null` ohne Übergabe. */
export function plakettenText(q) {
  if (!q) return null;
  const modus = MODI[q.modus] ?? 'Seq';
  const neu = q.neuereFassungVorhanden === true;
  const quelle = q.quelle?.projekt ? `Projekt „${q.quelle.projekt}“` : 'Live-Stand';
  return {
    kurz: neu ? `Seq · ${modus} · neu` : `Seq · ${modus}`,
    lang: `Aus dem Sequenzer · ${quelle} · Fassung ${String(q.quelle?.revision ?? '?').slice(0, 12)}`
      + (neu ? ' · eine neuere Fassung ist gespeichert' : '')
      + (q.quellstatus === 'nichtLesbar' ? ' · die Quelle ist derzeit nicht lesbar' : '')
      + (q.quellstatus === 'auswahlFehlt' ? ' · die gewählte Stimme fehlt im Plan, der Abgriff ist stumm' : ''),
  };
}

/** Der Auftrag zum Neu-Übertragen. */
export function neuUebertragenWunsch(auftrag, { revision, generation, projektId = null }) {
  if (!auftrag?.quelle || !auftrag.ziel?.deck || !revision || !Number.isSafeInteger(generation)) {
    throw Error('Auftrag, neue Fassung oder Deckgeneration fehlt.');
  }
  if (auftrag.modus === 'live-verbinden') throw Error('Eine Live-Verbindung folgt ihrer Quelle selbst; nichts neu zu übertragen.');
  const w = structuredClone(auftrag);
  w.quelle = { ...w.quelle, revision, projektId: w.quelle.projektId ?? projektId };
  w.ziel = { deck: auftrag.ziel.deck, erwarteteGeneration: generation };
  w.konfliktregel = 'ersetzen-wenn-gestoppt';
  return w;
}

async function json(antwort) {
  const text = await antwort.text();
  let wert = null;
  try { wert = text ? JSON.parse(text) : null; } catch { wert = null; }
  if (!antwort.ok) throw Error(wert?.grund ?? wert?.message ?? (text.trim() || `HTTP ${antwort.status}`));
  return wert;
}

export class TransferPlakette {
  constructor({ deck, wurzel, ort, token = sitzungstoken, fetcher = (...a) => fetch(...a), jetzt = () => performance.now(),
    pause = ms => new Promise(r => setTimeout(r, ms)) }) {
    this.deck = deck;
    this.token = token;
    this.fetcher = fetcher;
    this.jetzt = jetzt;
    this.pause = pause;
    this.q = null;
    this.laeuft = false;
    this.arbeitet = false;
    this.rueckfrage = null;
    this.transfer = erstelleSeqTransfer({ token, fetch: fetcher, pause });
    const d = wurzel.ownerDocument;
    const el = (tag, klasse, text = '') => Object.assign(d.createElement(tag), { className: klasse, textContent: text });
    if (!d.querySelector('link[data-deck-transfer]')) {
      const stil = el('link', ''); stil.rel = 'stylesheet'; stil.href = '/css/deck-transfer.css'; stil.dataset.deckTransfer = 'true';
      d.head.append(stil);
    }
    this.knopf = el('button', 'transfer-plakette');
    this.knopf.type = 'button';
    this.knopf.hidden = true;
    this.knopf.dataset.rolle = 'transfer-plakette';
    this.knopf.setAttribute('aria-haspopup', 'dialog');
    this.knopf.addEventListener('click', () => this.oeffnen());
    const detail = ort?.querySelector('[data-rolle="analyse-detail"]');
    if (detail) ort.insertBefore(this.knopf, detail); else ort?.append(this.knopf);

    this.dialog = el('dialog', 'transfer-herkunft');
    this.dialog.id = `transfer-herkunft-${deck}`;
    this.knopf.setAttribute('aria-controls', this.dialog.id);
    const titel = el('h2', '', `Herkunft · Deck ${deck.toUpperCase()}`);
    titel.id = `${this.dialog.id}-titel`;
    this.dialog.setAttribute('aria-labelledby', titel.id);
    this.lang = el('p', 'transfer-herkunft-text');
    this.detail = el('p', 'transfer-herkunft-detail');
    this.neu = el('button', 'knopf', 'Neu übertragen …');
    this.zurueck = el('button', 'knopf', 'Vorige Fassung zurück');
    this.abbruch = el('button', 'knopf transfer-abbrechen', 'Übertragung abbrechen');
    this.abbruch.hidden = true;
    const schliessen = el('button', 'knopf', 'Schließen');
    for (const k of [this.neu, this.zurueck, this.abbruch, schliessen]) k.type = 'button';
    this.stand = el('p', 'transfer-herkunft-stand');
    this.stand.setAttribute('role', 'status');
    const knoepfe = el('div', 'transfer-herkunft-knoepfe');
    knoepfe.append(this.neu, this.zurueck, this.abbruch, schliessen);
    this.dialog.append(titel, this.lang, this.detail, knoepfe, this.stand);
    this.dialog.addEventListener('keydown', e => e.stopPropagation());
    this.dialog.addEventListener('cancel', e => { if (this.arbeitet) e.preventDefault(); });
    this.dialog.addEventListener('close', () => { if (this.knopf.isConnected && !this.knopf.hidden) this.knopf.focus({ preventScroll: true }); });
    schliessen.addEventListener('click', () => { if (!this.arbeitet) this.dialog.close(); });
    this.neu.addEventListener('click', () => this.mitRueckfrage('neu', () => this.neuUebertragen()));
    this.zurueck.addEventListener('click', () => this.mitRueckfrage('zurueck', () => this.vorigeZurueck()));
    this.abbruch.addEventListener('click', async () => {
      if (!this.arbeitet || this.laufart !== 'neu') return;
      this.abbruch.disabled = true;
      try {
        await this.transfer.abbrechen();
        this.stand.textContent = 'Abbruch angefordert · Ende der Übertragung wird abgewartet.';
      } catch (e) {
        this.stand.textContent = e.message;
        this.abbruch.disabled = false;
      }
    });
    wurzel.append(this.dialog);
  }

  url(pfad, werte = {}) {
    return `${pfad}?${new URLSearchParams({ token: this.token(), ...werte })}`;
  }

  aktualisiere(deck) {
    const q = deck?.transferQuelle ?? null;
    this.q = q;
    this.laeuft = deck?.laeuft === true;
    const text = plakettenText(q);
    if (!text) {
      if (!this.knopf.hidden) this.knopf.hidden = true;
      if (this.dialog.open && !this.arbeitet) this.dialog.close();
      return;
    }
    if (this.knopf.hidden) this.knopf.hidden = false;
    if (this.knopf.textContent !== text.kurz) this.knopf.textContent = text.kurz;
    const neu = String(q.neuereFassungVorhanden === true);
    if (this.knopf.dataset.neu !== neu) this.knopf.dataset.neu = neu;
    const label = `${text.lang}. Herkunft öffnen`;
    if (this.knopf.getAttribute('aria-label') !== label) this.knopf.setAttribute('aria-label', label);
    if (this.dialog.open) this.zeichne();
  }

  oeffnen() {
    if (!this.q || this.dialog.open) return;
    this.rueckfrage = null;
    this.stand.textContent = '';
    this.detail.textContent = 'Herkunft wird gelesen …';
    this.zeichne();
    this.dialog.showModal();
    this.liesDetail().catch(e => { this.detail.textContent = `Herkunft nicht lesbar: ${e.message}`; });
  }

  async liesDetail() {
    const a = await json(await this.fetcher(this.url('/seq-transfer', { deck: this.deck }), { cache: 'no-store' }));
    const q = a?.quelle;
    if (!q) { this.detail.textContent = 'Keine Sequenzer-Übergabe mehr auf diesem Deck.'; return; }
    const datei = typeof q.pfad === 'string' ? q.pfad.split(/[\\/]/).at(-1) : null;
    this.detail.textContent = [
      datei ? `Datei ${datei}` : null,
      Number.isSafeInteger(q.frames) ? `${q.frames.toLocaleString('de-DE')} Frames bei ${Number(q.abtastrate).toLocaleString('de-DE')} Hz` : null,
      q.bereich ? `Ticks ${q.bereich.vonTick}–${q.bereich.bisTick}` : 'ganze Folge',
      q.trackIds?.length ? `${q.trackIds.length} Stimmen gewählt` : 'alle Stimmen',
      (q.modus ?? this.q?.modus) === 'live-verbinden' ? null : `gerechnet ${SEQ_TRANSFER_TROCKEN}`,
      q.grund ? `Grund: ${q.grund}` : null,
    ].filter(Boolean).join(' · ');
  }

  zeichne() {
    const text = plakettenText(this.q);
    this.lang.textContent = text?.lang ?? 'Keine Sequenzer-Übergabe auf diesem Deck.';
    const live = this.q?.modus === 'live-verbinden';
    const neuGrund = !this.q ? 'Keine Übergabe.'
      : live ? 'Eine Live-Verbindung folgt ihrer Quelle selbst.'
        : this.laeuft ? `Deck ${this.deck.toUpperCase()} spielt — erst anhalten; ein spielendes Deck wird nie ersetzt.`
          : null;
    const zurueckGrund = !this.q?.vorige ? 'Keine vorige Fassung bekannt.' : neuGrund;
    this.neu.disabled = this.arbeitet || !!neuGrund;
    this.zurueck.disabled = this.arbeitet || !!zurueckGrund;
    this.abbruch.hidden = !this.arbeitet || this.laufart !== 'neu';
    const gilt = this.rueckfrage && this.jetzt() - this.rueckfrage.zeit < RUECKFRAGE_MS ? this.rueckfrage.art : null;
    this.neu.textContent = gilt === 'neu' ? 'Deck ersetzen — noch einmal klicken' : 'Neu übertragen …';
    this.zurueck.textContent = gilt === 'zurueck' ? 'Zurückholen — noch einmal klicken' : 'Vorige Fassung zurück';
    this.neu.title = neuGrund ?? 'Rechnet die gespeicherte Fassung neu und ersetzt das gestoppte Deck.';
    this.zurueck.title = zurueckGrund ?? 'Legt die vorige Übergabedatei wieder auf dieses gestoppte Deck.';
    if (!this.arbeitet && !this.stand.textContent && (neuGrund || this.q?.neuereFassungVorhanden !== true)) {
      this.stand.textContent = neuGrund ?? 'Die Fassung auf dem Deck ist die zuletzt gelesene.';
    }
  }

  mitRueckfrage(art, tat) {
    if (this.arbeitet) return;
    const gilt = this.rueckfrage?.art === art && this.jetzt() - this.rueckfrage.zeit < RUECKFRAGE_MS;
    if (!gilt) { this.rueckfrage = { art, zeit: this.jetzt() }; this.stand.textContent = ''; this.zeichne(); return; }
    this.rueckfrage = null;
    this.arbeitet = true;
    this.laufart = art;
    this.abbruch.disabled = false;
    this.zeichne();
    const knopf = art === 'neu' ? this.neu : this.zurueck;
    tat().then(satz => { this.stand.textContent = satz; })
      .catch(e => { this.stand.textContent = e.message; })
      .finally(() => {
        this.arbeitet = false;
        this.laufart = null;
        this.zeichne();
        if (this.dialog.open) (knopf.disabled ? this.dialog.querySelector('button:not([disabled])') : knopf)?.focus({ preventScroll: true });
      });
  }

  async neuUebertragen() {
    const q = this.q;
    const status = await json(await this.fetcher(this.url('/seq-transfer', { operationId: q.operationId }), { cache: 'no-store' }));
    const auftrag = status?.auftrag;
    const lesen = auftrag?.quelle?.projekt ? { projekt: auftrag.quelle.projekt } : {};
    if (auftrag?.quelle?.seqDeck) lesen.seqDeck = auftrag.quelle.seqDeck;
    const quelle = await json(await this.fetcher(this.url('/seq-transfer', lesen), { cache: 'no-store' }));
    const wunsch = neuUebertragenWunsch(auftrag, { revision: quelle?.quelle?.revision, generation: q.generation,
      projektId: quelle?.quelle?.projektId ?? null });
    this.stand.textContent = 'Wird neu gerechnet und übertragen …';
    const e = await this.transfer.starten(wunsch);
    return `Neu übertragen · Fassung ${String(e.ergebnis?.quelle?.revision ?? '?').slice(0, 12)} · Auftrag ${e.operationId}. Die vorige Fassung bleibt zurückholbar.`;
  }

  async vorigeZurueck() {
    const q = this.q;
    const a = await json(await this.fetcher(this.url('/seq-transfer/zurueck', { operationId: q.vorige, erwarteteGeneration: String(q.generation) }),
      { method: 'POST' }));
    this.stand.textContent = 'Vorige Fassung wird geladen …';
    for (let i = 0; i < 480; i++) {
      await this.pause(250);
      const s = await json(await this.fetcher(this.url('/seq-transfer', { operationId: a.operationId }), { cache: 'no-store' }));
      if (s.status === 'angewendet') return `Vorige Fassung liegt wieder auf Deck ${this.deck.toUpperCase()} · Auftrag ${a.operationId}.`;
      if (s.status === 'gescheitert') throw Error(s.ergebnis?.grund ?? 'Vorige Fassung nicht übernommen; Deck unverändert.');
    }
    throw Error(`Ergebnis unbekannt · Auftrag ${a.operationId} lesend prüfen.`);
  }

  entfernen() {
    if (this.dialog.open) this.dialog.close();
    this.dialog.remove();
    this.knopf.remove();
  }
}
