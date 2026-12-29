/**
 * Sperrgründe des Sequenzer-Studios.
 *
 * Ein ausgegrauter Knopf, der nicht sagt warum, wirkt wie eine kaputte App. Diese
 * Datei beantwortet für den Musterbereich des Studios — die acht Musterknöpfe und
 * die Tasten 1 bis 8, Länge, Kopie, Leeren, Wiederholen, Kette, Start, Aufnehmen
 * und die beiden Noteneditoren — eine Frage: Was sperrt ihn gerade, und welcher
 * Griff hebt die Sperre auf, ohne die Engine neu zu starten?
 */

/** So lange bleibt eine kurze Sperre still, in Millisekunden. Jeder Notengriff
 * sperrt den Musterbereich für einen Augenblick (Sichern, Plan tauschen); ein
 * Satz, der bei jedem Griff aufblinkt und die Zeile darunter verschiebt, wäre
 * schlimmer als keiner. Wer es in dieser Zeit versucht, sieht den Grund sofort. */
export const SEQ_SPERRE_ZEIGEN_MS = 1000;

/** Die Rückwege. Jeder ist ein Griff, den das Studio ohnehin hat — die
 * Sperrzeile drückt ihn nur an der Stelle, an der man hängen bleibt. */
export const SEQ_RUECKWEGE = Object.freeze({
  // Der erste Weg aus einem fremden Stand, wenn ein Feldkonflikt offen ist: je Feld wählen statt alles zu verwerfen.
  // Er öffnet die Konfliktwahl in „Muster-Werkzeuge“.
  konflikt: 'Konflikt lösen',
  neuLaden: 'Neu laden',
  entwurfVerwerfen: 'Entwurf verwerfen',
  aufnahmeBeenden: 'Aufnahme beenden',
  aufnahmeSichern: 'Aufnahme sichern',
  aufnahmeVerwerfen: 'Aufnahme verwerfen',
  deckSequenzer: 'Deck als Sequenzer nutzen',
  pult: 'Zum Pult',
});

/** Die Sperrzustände des Musterbereichs, in der Reihenfolge, in der einer den
 * nächsten überdeckt. Was zuerst aufgehoben werden muss, steht vorn: Ohne
 * Engine hilft kein „Neu laden“, und eine laufende Aufnahme muss erst enden,
 * ehe ein fremder Stand geholt werden kann. */
export const SEQ_SPERRCODES = Object.freeze([
  'getrennt', 'engine', 'deckOhneSequenzer',
  'aufnahmeLaeuft', 'aufnahmeWartet', 'laedt', 'auftrag', 'geste',
  'fremd', 'aufnahmeEntwurf', 'nachladen', 'entwurf', 'ungeladen', 'adresse',
]);

/** „Global“ oder „Deck C“ — wie die Wahl „Bearbeiten“ im Kopf es nennt. */
export function seqAdressName(adresse) {
  return !adresse || adresse === 'global' ? 'Global' : `Deck ${String(adresse).toUpperCase()}`;
}

const sperre = (code, art, grund, weg, rueckwege) => ({ code, art, grund, weg, rueckwege });

/**
 * Der Sperrgrund des Musterbereichs, oder `null`, wenn er frei ist.
 *
 * `z` ist der Stand des Editors:
 * - `bedienbar` — Engine verbunden, Audio da und, bei einem Deck, dessen Sequenzer an;
 *   `grund` sagt, warum nicht: `getrennt`, `ohneAudio` oder `deckOhneSequenzer`.
 */
export function seqSperre(z = {}) {
  const a = z.aufnahme ?? {};
  const ziel = z.ziel ?? 'global', offen = z.offen ?? null;
  const zielName = seqAdressName(ziel);
  const wechsel = !!z.bereit && offen !== null && offen !== ziel;
  const neuLaden = wechsel ? `„Neu laden“ öffnet ${zielName}` : '„Neu laden“ holt den gesicherten Stand';
  if (!z.bedienbar) {
    if (z.grund === 'getrennt') {
      return sperre('getrennt', 'bleibt', 'keine Verbindung zur Engine',
        'die Oberfläche verbindet sich von selbst wieder, sobald die Engine läuft', []);
    }
    if (z.grund === 'deckOhneSequenzer') {
      return sperre('deckOhneSequenzer', 'bleibt', `${zielName} hat noch keinen eigenen Sequenzer`,
        '„Deck als Sequenzer nutzen“ oder oben „Bearbeiten“ auf „Global“ stellen', ['deckSequenzer']);
    }
    return sperre('engine', 'bleibt', 'die Audio-Engine ist nicht bereit',
      'im Pult Verbindung und Audioausgabe prüfen', ['pult']);
  }
  if (a.offen && a.an) return sperre('aufnahmeLaeuft', 'bleibt', 'die Studioaufnahme läuft', '', ['aufnahmeBeenden']);
  if (a.offen && a.pending > 0) {
    return sperre('aufnahmeWartet', 'kurz', 'die Aufnahme wartet auf die Bestätigung ihrer Noten',
      'höchstens zehn Sekunden', ['aufnahmeVerwerfen']);
  }
  if (z.beschaeftigt && z.dokumentWechselt) return sperre('laedt', 'kurz', 'das Projekt wird geladen', 'gleich wieder frei', []);
  if (z.beschaeftigt || z.pending) return sperre('auftrag', 'kurz', 'ein Projektauftrag läuft', 'gleich wieder frei', []);
  if (z.geste) return sperre('geste', 'kurz', 'es wird gerade gezogen', 'loslassen oder Escape', []);
  if (z.fremd) {
    // `konflikt`: ein Feldkonflikt wartet auf Wahl. Dann ist sie der erste Weg.
    const weg = wechsel ? neuLaden : z.konflikt ? '„Konflikt lösen“ wählt je Feld, „Neu laden“ holt den neuen Stand'
      : '„Neu laden“ holt den neuen Stand';
    return sperre('fremd', 'bleibt', 'das Projekt wurde anderswo geändert', weg, ['konflikt', 'neuLaden']);
  }
  if (a.offen) {
    return sperre('aufnahmeEntwurf', 'bleibt', 'ein Aufnahmeentwurf ist offen', 'sichern oder verwerfen',
      ['aufnahmeSichern', 'aufnahmeVerwerfen']);
  }
  if (z.nachladen) return sperre('nachladen', 'bleibt', 'gesichert, aber noch nicht zurückgelesen', neuLaden, ['neuLaden']);
  if (z.entwurf) {
    return sperre('entwurf', 'bleibt', 'ein Notenentwurf ist nicht gesichert',
      wechsel ? `„Entwurf verwerfen“ öffnet ${zielName}` : '„Entwurf verwerfen“ lädt den gesicherten Stand',
      ['entwurfVerwerfen']);
  }
  if (!z.bereit) {
    return sperre('ungeladen', z.versucht ? 'bleibt' : 'kurz', 'kein Projekt geladen',
      '„Neu laden“ versucht es noch einmal', ['neuLaden']);
  }
  if (wechsel) {
    return sperre('adresse', z.versucht ? 'bleibt' : 'kurz', `oben ist ${zielName} gewählt, offen ist noch ${seqAdressName(offen)}`,
      `„Neu laden“ öffnet ${zielName}`, ['neuLaden']);
  }
  return null;
}

/** Was einen Wechsel der Ansicht, der Stimme oder den Weg zum Pult sperrt:
 * nur, was ungesicherte Arbeit verlöre — Aufnahme, laufender Auftrag, Geste
 * und Entwurf. Ein fremder Stand, eine andere Adresse oder eine fehlende
 * Engine sperren ihn nicht: Gerade dann muss man woandershin können. */
export function seqWechselSperre(z = {}) {
  return seqSperre({
    bedienbar: true, bereit: true, ziel: 'global', offen: 'global',
    aufnahme: z.aufnahme, beschaeftigt: z.beschaeftigt, dokumentWechselt: z.dokumentWechselt,
    pending: z.pending, geste: z.geste, entwurf: z.entwurf,
  });
}

/** Der Satz für die Sperrzeile: was gesperrt ist, warum, und der Weg hinaus. */
export function seqSperrSatz(s, was = 'Muster') {
  if (!s) return '';
  return `${was} gesperrt: ${s.grund}${s.weg ? ` – ${s.weg}` : ''}.`;
}

/** Bis zu zwei Rückwege, die gerade ausführbar sind. `kann` sagt je Griff, ob
 * sein Knopf im Studio frei ist — ein angebotener Rückweg, der selbst gesperrt
 * ist, wäre nur ein zweiter stiller Knopf. */
export function seqSperrKnoepfe(s, kann = {}) {
  return (s?.rueckwege ?? []).filter((tat) => kann[tat]).slice(0, 2).map((tat) => ({ tat, text: SEQ_RUECKWEGE[tat] }));
}

/**
 * Ob die Sperrzeile steht: eine bleibende Sperre sofort, eine kurze erst nach
 * einem Versuch an ihr oder wenn sie länger als `SEQ_SPERRE_ZEIGEN_MS` dauert. Ein
 * Zug hängt an der eigenen Hand: Wer lange zieht, weiß es, und eine Warnung mitten
 * im Griff störte ihn. Er zeigt sich nur nach einem Versuch.
 */
export function seqSperreSichtbar(s, { jetzt = 0, seit = 0, versucht = null } = {}) {
  if (!s) return false;
  return s.art === 'bleibt' || versucht === s.code || (s.code !== 'geste' && jetzt - seit >= SEQ_SPERRE_ZEIGEN_MS);
}
