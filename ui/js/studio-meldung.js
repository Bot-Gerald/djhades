// Was eine Meldung im Studio heißt: ein deutscher Satz mit Spur, Regler und Muster statt einer Kennung.
//
// Die Engine nennt in ihren Absagen Kennungen („Spur 7f3c… fehlt“, „Der Regler „mono.cutoff“ fehlt“).

const PRAEFIX = /^(Die Engine (lehnt|verweigert|meldet)[^:]*|Engine|Fehler|\w*Error):\s*/;
const OHNE_VERBINDUNG = /Failed to fetch|NetworkError[^.·]*|Load failed|fetch failed/g;
/** Was die Engine über eine Datei sagt, ohne Pfad und Fehlernummer: ein Satz, der sagt, woran es liegt und was hilft. */
const DATEI = [[/Projekt nicht kanonisch ladbar:\s*/g, ''],
  [/Projekt ist durch einen anderen Prozess belegt \([\s\S]*$/, 'Ein anderes Programm hält die Datei deines Stücks gerade fest, oft der Virenschutz oder eine Datensicherung. Warte kurz und wiederhole den Griff.']];
/** Ältere Sätze der Engine schreiben Umlaute aus; auf dem Schirm stehen echte. */
const UMLAUTE = [['ueber', 'über'], ['Ueber', 'Über'], ['gueltig', 'gültig'], ['fuer', 'für'], ['Fuer', 'Für'], ['hoer', 'hör'], ['hoechst', 'höchst'],
  ['moeglich', 'möglich'], ['koenn', 'könn'], ['roess', 'röß'], ['loesch', 'lösch'], ['aender', 'änder'], ['Aender', 'Änder'], ['enthael', 'enthäl'],
  ['laeuft', 'läuft'], ['laeng', 'läng'], ['Laeng', 'Läng'], ['waehl', 'wähl'], ['zaehl', 'zähl'], ['naechst', 'nächst'], ['spaet', 'spät'],
  ['eraet', 'erät'], ['zurueck', 'zurück'], ['verfueg', 'verfüg'], ['fuehr', 'führ'], ['muess', 'müss'], ['tueck', 'tück']];
/** Für eine Kennung, die zu nichts Sichtbarem mehr gehört: am Satzanfang, mit „Den“, nach einem Verhältniswort. */
const DIESE = {
  Spur: ['Diese Spur', 'diese Spur', 'dieser Spur'], Muster: ['Dieses Muster', 'dieses Muster', 'diesem Muster'],
  Gerät: ['Dieses Gerät', 'dieses Gerät', 'diesem Gerät'], Effekt: ['Dieser Effekt', 'diesen Effekt', 'diesem Effekt'],
  Clip: ['Dieser Clip', 'diesen Clip', 'diesem Clip'], Fahrt: ['Diese Fahrt', 'diese Fahrt', 'dieser Fahrt'],
};
const ARTWORT = { 'Sequenzer-Spur': 'Spur', Notenspur: 'Spur', Effektautomation: 'Fahrt', Bahn: 'Fahrt' };
const ZEICHEN = '[\\p{L}\\p{N}_][\\p{L}\\p{N}_.:#|-]*';
const MIT_ART = new RegExp(`(?:(Die|Das|Der|Den|Dem|die|das|der|den|dem)\\s+)?(Sequenzer-Spur|Notenspur|Spur|Muster|Gerät|Effektautomation|Effekt|Bahn|Fahrt|Clip)\\s+„?(${ZEICHEN})“?`, 'gu');
const TOKEN = new RegExp(ZEICHEN, 'gu');
const technisch = (k) => /\p{L}[._#|]\p{L}|_/u.test(k) || (/\d/.test(k) && /[-:#|]/.test(k)) || /^[0-9a-f]{8,}$/i.test(k) || /\p{Ll}\p{Lu}/u.test(k);

/**
 * Wie die Dinge dieses Standes auf dem Schirm heißen.
 * @param {{projekt:object, besitzer:object, katalog?:object, name?:(spur:object)=>string}} stand `besitzer` aus `seqBesitzer`
 */
export function studioNamen({ projekt, besitzer, katalog = null, name = (s) => s.name }) {
  const kennungen = new Map(), regler = new Map(), rollen = new Map(), spuren = [];
  for (const art of [...(katalog?.klangarten ?? []), ...(katalog?.effektarten ?? [])]) {
    for (const p of art?.parameter ?? []) if (p?.id && p.name && !regler.has(p.id)) regler.set(p.id, p.name);
  }
  (besitzer?.spuren ?? []).forEach((s, i) => {
    const wort = `Spur ${i + 1}${name(s) ? ` · ${name(s)}` : ''}`;
    spuren.push(wort); kennungen.set(s.id, { art: 'spur', wort });
    (s.channel?.effects ?? []).forEach((e, n) => { if (e?.id) kennungen.set(e.id, { art: 'effekt', wort: `Effekt ${n + 1} an ${wort}` }); });
  });
  (besitzer?.muster ?? []).forEach((m, i) => kennungen.set(m.id, { art: 'muster', wort: `Muster ${i + 1}` }));
  const liste = projekt?.extensions?.beatgeraete?.liste;
  for (const g of Array.isArray(liste) ? liste : []) {
    if (!g?.id) continue;
    kennungen.set(g.id, { art: 'geraet', wort: g.name || 'Gerät' });
    for (const r of g.rollen ?? []) if (kennungen.has(r?.spur)) rollen.set(`${g.id}|${r.rolle}`, r.spur);
  }
  for (const b of projekt?.automation ?? []) {
    const spur = kennungen.get(b?.targetId);
    if (b?.id && spur) kennungen.set(b.id, { art: 'fahrt', wort: `Fahrt von ${regler.get(b.parameter) ?? 'einem Regler'} an ${spur.wort}` });
  }
  return { kennungen, regler, rollen, spuren };
}

/** Was in Anführungszeichen steht, ist ein Name und bleibt, wenn es keine Kennung ist. */
export function meldungKlartext(text, namen = null) {
  let t = DATEI.reduce((s, [von, nach]) => s.replace(von, nach), String(text ?? '').replace(PRAEFIX, '').replace(OHNE_VERBINDUNG, 'keine Verbindung zur Engine')).trim();
  // Je Wort, damit eine Kennung bleibt, wie sie nachzuschlagen ist.
  const umlaute = (wort) => technisch(wort) || namen?.kennungen.has(wort) ? wort : UMLAUTE.reduce((s, [von, nach]) => s.replaceAll(von, nach), wort);
  t = t.split(/(„[^“]*“)/).map((teil, i) => i % 2 ? teil : teil.replace(TOKEN, umlaute)).join('');
  if (!namen) return t;
  t = t.replace(MIT_ART, (ganz, artikel, wort, roh, stelle) => {
    const kennung = roh.replace(/[.:]+$/, ''), rest = roh.slice(kennung.length), da = namen.kennungen.get(kennung);
    if (da) return (da.art === 'geraet' ? `${artikel ? `${artikel} ` : ''}Gerät ${da.wort}` : da.wort) + rest;
    if (!technisch(kennung)) return ganz;
    const vor = t.slice(0, stelle), form = DIESE[ARTWORT[wort] ?? wort];
    if (/(^|[:.·—] ?)$/.test(vor)) return (artikel === 'Den' ? form[1].replace(/^d/, 'D') : form[0]) + rest;
    return (/\b(in|an|auf|von|zu|mit|bei) $/.test(vor) ? form[2] : form[1]) + rest;
  });
  t = t.replace(/„([^“]+)“/g, (ganz, k) => namen.regler.has(k) ? `„${namen.regler.get(k)}“` : ganz);
  t = t.replace(TOKEN, (roh) => {
    const kennung = roh.replace(/[.:]+$/, ''), rest = roh.slice(kennung.length);
    if (!technisch(kennung)) return roh;
    const wort = namen.kennungen.get(kennung)?.wort ?? namen.regler.get(kennung);
    return wort ? wort + rest : roh;
  });
  // „Spur 3“ zählt wie am Rack; beim ersten Mal steht der Name dabei.
  const genannt = new Set();
  t = t.replace(/\bSpur (\d{1,2})\b(?! ·)/g, (ganz, nr) => {
    const wort = namen.spuren[Number(nr) - 1];
    if (!wort || genannt.has(nr)) return ganz;
    genannt.add(nr); return wort;
  });
  return t.replace(/\.\s*·/g, ' ·').replace(/ {2,}/g, ' ').trim();
}

/** Woran eine abgelehnte Änderung hing: „Filter an Spur 4 · Bass, Muster 2“. Leer, wenn ihr Auftrag nichts Sichtbares nennt. */
export function meldungOrt(auftrag, namen) {
  const hat = { regler: new Set(), spur: new Set(), geraet: new Set(), muster: new Set() };
  const kenne = (k) => { const da = namen?.kennungen.get(k); if (da && hat[da.art]) hat[da.art].add(da.wort); };
  const lies = (x, tiefe, feld = '') => {
    if (typeof x === 'string') { if (/^(param|parameter|regler)$/.test(feld) && namen.regler.has(x)) hat.regler.add(namen.regler.get(x)); else kenne(x); return; }
    if (!x || typeof x !== 'object' || tiefe > 5) return;
    for (const [k, v] of Object.entries(x).slice(0, 64)) {
      if (!Array.isArray(x)) {
        const rolle = namen.rollen.get(`${auftrag.geraet}|${k}`);
        if (rolle) kenne(rolle);
        else if (typeof v === 'number' && namen.regler.has(k)) hat.regler.add(namen.regler.get(k));
        else kenne(k);
      }
      lies(v, tiefe + 1, k);
    }
  };
  if (!namen || !auftrag) return '';
  lies(auftrag, 0);
  const eins = (menge, viele) => menge.size > 1 ? `${menge.size} ${viele}` : [...menge][0] ?? '';
  const regler = eins(hat.regler, 'Regler'), wo = eins(hat.spur, 'Spuren') || eins(hat.geraet, 'Geräte'), muster = eins(hat.muster, 'Muster');
  return [regler && wo ? `${regler} an ${wo}` : regler || wo, muster].filter(Boolean).join(', ');
}

/** Der Ort vorn, der Grund dahinter: „Filter an Spur 4 · Bass, Muster 2 nicht gesichert: …“. */
export const meldungMitOrt = (ort, satz) => !ort ? satz : satz.startsWith('Nicht gesichert: ') ? `${ort} nicht gesichert: ${satz.slice(17)}` : `${ort}: ${satz}`;
