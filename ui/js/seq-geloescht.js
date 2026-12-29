/**
 * Eine Absage 404 allein beweist nichts, auch ein fremder Schlüssel bekommt sie. Erst wenn das Stück im Papierkorb steht,
 * sagt das Studio es.
 */
export function erstellePapierkorbWeg({fetch: hole = globalThis.fetch, token = () => ''} = {}) {
  let fund = null, sucht = false;
  const frage = (pfad, parameter, optionen) =>
    hole(`${pfad}?${new URLSearchParams({token: typeof token === 'function' ? token() : token, ...parameter})}`, optionen);
  return {
    /** Sieht nach, ob `name` im Papierkorb liegt; wahr, wenn sich dadurch etwas geändert hat. */
    async suche(name) {
      if (!name || sucht || fund?.name === name) return false;
      sucht = true;
      try {
        const r = await frage('/projekte-geloescht', {});
        // Das zuletzt Gelöschte steht zuerst.
        const da = r.ok ? (await r.json()).geloescht?.find(g => g.name === name) : null;
        if (!da) return false;
        fund = {name, kennung: da.kennung};
        return true;
      } catch { return false; } finally { sucht = false; }
    },
    /** Der Satz fürs Meldeband, solange genau dieses Stück fehlt; sonst `null`. */
    satz: name => fund && fund.name === name
      ? `„${name}“ wurde gelöscht und liegt im Papierkorb. Bis es zurück ist, wird nichts gesichert.` : null,
    /** Holt es zurück und nennt den Namen, unter dem es wieder liegt. */
    async zurueck() {
      if (!fund) return null;
      const r = await frage('/projekt-zurueckholen', {name: fund.kennung}, {method: 'POST'});
      if (r.status === 404) { fund = null; throw Error('Es liegt nicht mehr im Papierkorb.'); }
      if (!r.ok) throw Error(`Nicht zurückgeholt: ${await r.text()}`);
      const {name} = await r.json();
      fund = null;
      return name;
    },
    vergiss() { fund = null; },
  };
}
