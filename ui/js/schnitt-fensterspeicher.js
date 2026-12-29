// Eine zweite Schnittseite darf die Wiederherstellung dieses Fensters nicht ersetzen. Der
// geteilte Speicher bleibt der Austauschweg; sessionStorage traegt eine eigene Kopie.
const ZEIT = 'hades-schnitt-projekt-zeit';
const BESITZER = ZEIT + '-besitzer';
const RETTUNG = 'hades-schnitt-rettung:';
const QUITTUNG = 'hades-schnitt-rettung-quittiert:';

export function fensterSpeicher(geteilt, eigen) {
  // Eine Kennung je Dokument: Auch duplizierte Tabs mit kopiertem sessionStorage
  // schreiben danach in verschiedene Rettungen. Alte Kopien werden erst quittiert.
  const id = globalThis.crypto.randomUUID();
  const schluessel = RETTUNG + id;
  let uebernommen = null;
  return {
    getItem(schluessel) {
      try {
        const wert = eigen?.getItem(schluessel);
        if (wert !== null && wert !== undefined) return wert;
      } catch { /* ohne Sitzungsspeicher bleibt der geteilte Austauschweg */ }
      let wert = null;
      try { wert = geteilt?.getItem(schluessel) ?? null; } catch { /* privater Modus */ }
      try { eigen?.setItem(schluessel, wert ?? ''); } catch { /* privater Modus */ }
      return wert;
    },
    setItem(schluessel, wert) {
      // Die eigene Rettung zuerst: Auch ein voller geteilten Speicher darf sie nicht verschlucken.
      let gerettet = false;
      try { eigen?.setItem(schluessel, String(wert)); gerettet = Boolean(eigen); } catch { /* weiter zum Austausch */ }
      try {
        geteilt?.setItem(schluessel, String(wert));
        if (schluessel === ZEIT) geteilt?.setItem(BESITZER, id);
      } catch (fehler) { if (!gerettet) throw fehler; }
    },
    removeItem(schluessel) {
      // Ein leerer Wert ist eine eigene Aussage. Entfernen aus sessionStorage gaebe wieder
      // die Rettungsmarke eines Nachbarfensters frei.
      try { eigen?.setItem(schluessel, ''); } catch { /* weiter zum Austausch */ }
      try {
        // Der Projektname allein beweist keinen Besitz.
        if (schluessel !== ZEIT || geteilt?.getItem(BESITZER) === id) {
          geteilt?.removeItem(schluessel);
          if (schluessel === ZEIT) geteilt?.removeItem(BESITZER);
        }
      } catch { /* privater Modus */ }
    },
    uebernehmen(schluessel, wert) {
      try { eigen?.setItem(schluessel, String(wert ?? '')); } catch { /* privater Modus */ }
    },
    retten(name, inhalt, zeit) {
      if (!name || typeof inhalt !== 'string' || !Number.isSafeInteger(zeit) || zeit <= 0) return false;
      const text = JSON.stringify({ v: 1, name, inhalt, zeit });
      try {
        if (!geteilt) return false;
        geteilt.setItem(schluessel, text);
        eigen?.setItem('hades-schnitt-rettung-eigen', schluessel);
        return true;
      } catch { return false; }
    },
    rettungen() {
      const ergebnis = [];
      try {
        for (let i = 0; i < geteilt.length; i++) {
          const key = geteilt.key(i);
          if (!key?.startsWith(RETTUNG)) continue;
          try {
            const text = geteilt.getItem(key), r = JSON.parse(text);
            if (geteilt.getItem(QUITTUNG + key.slice(RETTUNG.length)) === text) continue;
            if (r?.v === 1 && typeof r.name === 'string' && /^[A-Za-z0-9 _-]{1,64}$/.test(r.name)
                && typeof r.inhalt === 'string' && Number.isSafeInteger(r.zeit) && r.zeit > 0) {
              ergebnis.push({ ...r, key, text });
            }
          } catch { /* Eine defekte Rettung verdeckt keine andere. */ }
        }
      } catch { /* privater Modus */ }
      return ergebnis.sort((a, b) => b.zeit - a.zeit || a.key.localeCompare(b.key));
    },
    rettungWaehlen(r) { uebernommen = r; },
    rettungQuittieren() {
      try {
        geteilt?.removeItem(schluessel);
        // Die Quittung nennt exakt die uebernommenen Bytes. Kein Lesen-und- Loeschen einer
        // fremden Datei: Ein Nachbar kann gleichzeitig schreiben.
        if (uebernommen) geteilt.setItem(QUITTUNG + uebernommen.key.slice(RETTUNG.length), uebernommen.text);
        uebernommen = null;
      } catch { /* Die Kopie bleibt im Zweifel erhalten. */ }
    },
  };
}

export function browserFensterSpeicher(fenster = globalThis) {
  let geteilt = null, eigen = null;
  try { geteilt = fenster.localStorage; } catch { /* privater Modus */ }
  try { eigen = fenster.sessionStorage; } catch { /* privater Modus */ }
  const speicher = fensterSpeicher(geteilt, eigen);
  try {
    const key = eigen?.getItem('hades-schnitt-rettung-eigen');
    const r = speicher.rettungen().find(r => r.key === key);
    if (r) speicher.rettungWaehlen(r);
  } catch { /* privater Modus */ }
  // Ein gemeinsamer Schnappschuss vor dem ersten asynchronen Laden der Projektliste.
  for (const key of ['hades-schnitt', 'hades-schnitt-projekt', 'hades-schnitt-projekt-zeit']) speicher.getItem(key);
  return speicher;
}
