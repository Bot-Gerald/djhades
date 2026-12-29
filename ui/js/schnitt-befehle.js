/**
 * Globale Schnittbefehle: statische Matcher und Hilfe in derselben Zeile. Aktionen
 * und Eingangs-/Fokusregeln stehen in der Schnittclosure.
 * Pointer-/Übersicht-/Eingabefeldregeln haben ihre eigenen Handler.
 */
import {AUSWAHL_GESTEN} from './schnitt-auswahl.js';
export const SCHNITT_BEFEHLSREGISTER = Object.freeze([
  {id:'escape',vorab:true,trifft:e=>e.key==='Escape',hilfeVon:'alle'},
  {id:'hilfe',vorab:true,trifft:e=>e.key==='?',hilfe: [{"taste":"?","was":"Diese Karte","reihenfolge":51}]},
  { id: "spielen", trifft: e => e.key === ' ' || e.code === 'Space', hilfe: [{"taste":"Leertaste","was":"Abspielen ab der Einfügestelle / Pause — wo der Kopf anhält, steht sie danach","reihenfolge":0},{"taste":"Umschalt + Leertaste","was":"Abspielen mit Vorlauf vor der Einfügestelle (Takte links wählbar)","reihenfolge":1}] },
  { id: "anfang", trifft: e => e.key === 'Home', hilfe: [{"taste":"Pos1","was":"Die Einfügestelle an den Anfang","reihenfolge":3}] },
  { id: "ende", trifft: e => e.key === 'End', hilfe: [{"taste":"Ende","was":"Die Einfügestelle ans Ende der Fläche","reihenfolge":3.5}] },
  { id: "zoom", trifft: e => (e.key === 'z' || e.key === 'Z') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"Z","was":"Nahansicht auf die Einfügestelle — sie in die Mitte, ein Schlag ins Fenster","reihenfolge":19},{"taste":"Umschalt + Z","was":"Zoom auf Auswahl, sonst auf alles","reihenfolge":20}] },
  { id: "schleife", trifft: e => (e.key === 'l' || e.key === 'L') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"L","was":"Schleife an / aus — über den Zeitbereich, sonst über die gewählten Clips, sonst über den zuletzt gezogenen Bereich","reihenfolge":17}] },
  // Der Zeitbereich: B legt ihn ohne Maus an; was sonst die Auswahl meint, meint dann ihn.
  { id: "zeitbereich", trifft: e => (e.key === 'b' || e.key === 'B') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"B","was":"Zeitbereich anlegen — über die gewählten Clips, sonst ein Takt ab der Einfügestelle; die Pfeiltasten ziehen seine Kante","reihenfolge":16.4}] },
  { id: "region", trifft: e => (e.key === 'r' || e.key === 'R') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"R","was":"Region über die gewählten Clips","reihenfolge":43},{"taste":"Umschalt + R","was":"Region zwischen den Marken um die Einfügestelle","reihenfolge":44}] },
  { id: "warp", trifft: e => (e.key === 'w' || e.key === 'W') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"W","was":"Tempo des Clips auf das Projekt angleichen (Warp)","reihenfolge":25}] },
  { id: "teilenKopf", trifft: e => (e.key === 's' || e.key === 'S') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"S / Strg + E","was":"An der Einfügestelle teilen — die Auswahl, sonst alles darunter; wirkt auf den Bereich im Band (Auswahl, Spur, Alle). Geht ein Ziel nicht, geht keins","reihenfolge":22}] },
  { id: "teilenMarke", trifft: e => (e.key === 't' || e.key === 'T') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"T","was":"An der Einfügestelle teilen, nur hier: ohne Auswahl zuerst auf der Zielspur; wirkt auf den Bereich im Band","reihenfolge":23}] },
  { id: "schnittHoeren", trifft: e => (e.key === 'h' || e.key === 'H') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"H","was":"Den letzten Schnitt hören — genau seine Naht, eine Viertelsekunde davor und danach als Schleife; nach Strg + Z noch einmal H: so klingt es ohne den Schnitt","reihenfolge":24}] },
  { id: "loeschenNachruecken", trifft: e => e.key === 'Delete' && e.shiftKey, hilfe: [{"taste":"Umschalt + Entf","was":"Löschen, die Spur rückt nach","reihenfolge":31},{"taste":"Alt + Umschalt + Entf","was":"Löschen, ALLE Spuren rücken nach","reihenfolge":32}] },
  { id: "loeschen", trifft: e => e.key === 'Delete' || e.key === 'Backspace', hilfe: [{"taste":"Entf","was":"Die gewählten Clips löschen","reihenfolge":30},{"taste":"Rücktaste","was":"Die gewählten Clips löschen","reihenfolge":30.5}] },
  { id: "alle", trifft: e => e.ctrlKey && !e.altKey && !e.shiftKey && (e.key === 'a' || e.key === 'A'), hilfe: AUSWAHL_GESTEN.map((g,i) => ({taste:g.taste,was:g.was,reihenfolge:33+i})) },
  { id: "verlauf", trifft: e => e.ctrlKey && !e.altKey && (e.key === 'z' || e.key === 'Z'), hilfe: [{"taste":"Strg + Z / Strg + Y","was":"Rückgängig / Wiederholen","reihenfolge":47},{"taste":"Strg + Umschalt + Z","was":"Wiederholen","reihenfolge":47.5}] },
  { id: "wiederholen", trifft: e => e.ctrlKey && !e.altKey && (e.key === 'y' || e.key === 'Y'), hilfeVon:'verlauf' },
  { id: "duplizieren", trifft: e => e.ctrlKey && !e.altKey && (e.key === 'd' || e.key === 'D'), hilfe: [{"taste":"Strg + D","was":"Die gewählten Clips verdoppeln — die ganze Auswahl rückt um ihre Spanne; passt eine Kopie nicht, entsteht keine","reihenfolge":26}] },
  { id: "kopieren", trifft: e => e.ctrlKey && !e.altKey && (e.key === 'c' || e.key === 'C'), hilfe: [{"taste":"Strg + C","was":"Gewählte Clips kopieren","reihenfolge":27}] },
  { id: "einfuegen", trifft: e => e.ctrlKey && !e.altKey && (e.key === 'v' || e.key === 'V'), hilfe: [{"taste":"Strg + V","was":"Einfügen an der Einfügestelle, auf der Zielspur","reihenfolge":28}] },
  { id: "teilenKopfAlias", trifft: e => e.ctrlKey && !e.altKey && (e.key === 'e' || e.key === 'E'), hilfeVon:'teilenKopf' },
  { id: "verbinden", trifft: e => e.ctrlKey && !e.altKey && (e.key === 'j' || e.key === 'J'), hilfe: [{"taste":"Strg + J","was":"Gewählte Clips verbinden","reihenfolge":29}] },
  { id: "inspektor", trifft: e => (e.key === 'i' || e.key === 'I') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"I","was":"Inspektor auf- und zuklappen — er zeigt und stellt, was gewählt ist","reihenfolge":52}] },
  { id: "marke", trifft: e => (e.key === 'm' || e.key === 'M') && !e.ctrlKey && !e.altKey && !e.metaKey, hilfe: [{"taste":"M","was":"Marke am Abspielkopf setzen (im Stand: an der Einfügestelle), noch einmal: benennen","reihenfolge":41},{"taste":"Umschalt + M","was":"Marke am Kopf wegnehmen","reihenfolge":42}] },
  { id: "pfeile", trifft: e => e.key === 'ArrowLeft' || e.key === 'ArrowRight', hilfe: [{"taste":"← →","was":"Die Einfügestelle um eine Rasterstufe","reihenfolge":7},{"taste":"Strg + ← →","was":"Die Einfügestelle um ein Sechzehntel, egal was eingestellt ist","reihenfolge":8},{"taste":"Umschalt + ← →","was":"Die Einfügestelle um EIN Sample","reihenfolge":9},{"taste":"Alt + ← →","was":"Die Einfügestelle um eine Rasterstufe — ein laufender Kopf springt mit","reihenfolge":11},{"taste":"Alt + Umschalt + ← →","was":"Die Einfügestelle um einen Takt — ein laufender Kopf springt mit","reihenfolge":12},{"taste":"Alt + Strg + ← →","was":"Die Einfügestelle zur nächsten Clipkante — ein laufender Kopf springt mit","reihenfolge":13}] },
  // Die Werkzeuge: Die Tasten selbst wertet `werkzeugAusTaste` nach der Lage der Taste aus (`e.code`), darum stehen sie hier
  // als Hinweis und nicht als Matcher - dieses Register vergleicht Zeichen.
  {id:"hinweis-werkzeug",hilfe:[{"taste":"1 · 2 · 3 · 4","was":"Werkzeug: Zeiger · Klinge · Schieben · Lupe","reihenfolge":8},{"taste":"Klinge: Klick","was":"Den Clip unter dem Zeiger am Raster teilen — Alt: frei, Umschalt: alle Spuren","reihenfolge":9}]},
  {id:"hinweis-inspektor",hilfe:[{"taste":"Doppelklick auf einen Clip","was":"Inspektor aufklappen und den Namen ändern","reihenfolge":9.6}]},
  {id:"hinweis-griffe",hilfe:[{taste:'Tab / Pfeile / Umschalt + Pfeile',was:'Am Blendengriff oben: Blendendauer ändern; an den Kanten darunter: kürzen. Umschalt bewegt fein. Sehr kurze Clips zuerst mit Umschalt + Z vergrößern und eine größere Spurhöhe wählen',reihenfolge:40.5}]},
  {id:"hinweis-kontext",hilfe:[{"taste":"Rechtsklick auf einen Clip","was":"Menü: hier teilen, doppeln, kopieren, löschen","reihenfolge":9.5}]},
  {id:"hinweis-2",hilfe:[{"taste":"Stopp-Knopf","was":"Anhalten und an den Anfang — die Einfügestelle steht dann dort","reihenfolge":2}]},
  {id:"hinweis-4",hilfe:[{"taste":"Klick in eine Spur","was":"Die Einfügestelle dorthin (blaue Linie): Dort wird abgespielt, eingefügt und geteilt; die Spur wird die Zielspur","reihenfolge":4}]},
  {id:"hinweis-5",hilfe:[{"taste":"Alt + Klick","was":"Die Einfügestelle frei setzen, ohne Raster","reihenfolge":5}]},
  {id:"hinweis-6",hilfe:[{"taste":"Ziehen an der blauen Linie","was":"Die Einfügestelle verschieben; Alt dabei: frei","reihenfolge":6}]},
  {id:"hinweis-10",hilfe:[{"taste":"Klick auf die Zahl oben","was":"Die Stelle eintippen: 3.2, 4,125 s oder #198000","reihenfolge":10}]},
  {id:"hinweis-14",hilfe:[{"taste":"Klick ins Lineal","was":"Die Einfügestelle dorthin — auch ein laufender Kopf springt hin; Alt: frei, ohne Raster","reihenfolge":14}]},
  {id:"hinweis-15",hilfe:[{"taste":"Ziehen IM Lineal","was":"Hörbar suchen (Scrub) — wo man loslässt, steht die Einfügestelle","reihenfolge":15}]},
  {id:"hinweis-16",hilfe:[{"taste":"Ziehen ÜBER dem Lineal","was":"Schleife setzen","reihenfolge":16}]},
  {id:"hinweis-zeitbereich",hilfe:[{"taste":"Umschalt + Ziehen IM Lineal","was":"Zeitbereich aufziehen — über alle Spuren; Alt: frei, ohne Raster","reihenfolge":16.1},{"taste":"Umschalt + Klick ins Lineal","was":"Zeitbereich von der Einfügestelle bis hierher","reihenfolge":16.2},{"taste":"Zeitbereich · Strg + C","was":"Den Zeitbereich kopieren — Strg + V setzt ihn an der Einfügestelle auf denselben Spuren ein","reihenfolge":16.3},{"taste":"Zeitbereich · Entf","was":"Den Zeitbereich leeren — die Zeit bleibt als Stille","reihenfolge":16.32},{"taste":"Zeitbereich · Umschalt + Entf","was":"Die Zeit herausnehmen — alle Spuren rücken nach","reihenfolge":16.34},{"taste":"Reiter über dem Zeitbereich","was":"Klick: seine Befehle (auch Rechtsklick in den Bereich) · Ziehen: den Inhalt verschieben · Esc hebt ihn auf","reihenfolge":16.5}]},
  {id:"hinweis-18",hilfe:[{"taste":"Strg + Rad","was":"Zoom zum Zeiger","reihenfolge":18}]},
  {id:"hinweis-21",hilfe:[{"taste":"Klick in die Übersicht","was":"Dorthin springen","reihenfolge":21}]},
  {id:"hinweis-40",hilfe:[{"taste":"Ziehen an einem gewählten Clip","was":"Alle gewählten Clips zusammen verschieben — dasselbe Delta, ein Schritt im Verlauf","reihenfolge":40}]},
  {id:"hinweis-45",hilfe:[{"taste":"Ziehen im Regionenband","was":"Region aufziehen · Klick springt hin · Doppelklick benennt","reihenfolge":45}]},
  {id:"hinweis-46",hilfe:[{"taste":"Entf (auf einer Region)","was":"Region wegnehmen","reihenfolge":46}]},
  {id:"hinweis-48",hilfe:[{"taste":"Alt + Ziehen (Clip)","was":"Frei verschieben, ohne Raster","reihenfolge":48},{"taste":"Strg beim Ziehen (Clip)","was":"Als Kopie ablegen — das Original bleibt liegen","reihenfolge":48.2},{"taste":"Schieben (3) oder der Streifen unten am Clip","was":"Slip: Inhalt wandert, Kanten bleiben — nur der angefasste Clip","reihenfolge":48.5}]},
  {id:"hinweis-49",hilfe:[{"taste":"Alt + Ziehen (aus der Liste)","was":"Frei, ohne Raster","reihenfolge":49}]},
  {id:"hinweis-orte",hilfe:[{"taste":"Strg + 1 · 2 · 3","was":"Pult · Studio · Schnitt nach vorn holen, im Fenster der App (im Browser wechselt die Taste die Registerkarte)","reihenfolge":50.4},{"taste":"Strg + Punkt","was":"Ins Studio, wenn der Schnitt als Reiter im Hauptfenster liegt","reihenfolge":50.5}]},
  {id:"hinweis-50",hilfe:[{"taste":"Knöpfe im Band","was":"Dieselben Befehle mit der Maus — die Taste steht klein im Knopf: ^ ist Strg, ⇧ ist Umschalt","reihenfolge":50}]},
].map(Object.freeze));
export function istSchnittTaste(e,id) {
  return SCHNITT_BEFEHLSREGISTER.find(r=>r.id===id)?.trifft?.(e) === true;
}
export function schnittTasteFinden(e) {
  return SCHNITT_BEFEHLSREGISTER.find(r=>!r.vorab && r.trifft?.(e)) ?? null;
}
export function schnittTastenHilfe() {
  const zeilen=new Map();
  for(const r of SCHNITT_BEFEHLSREGISTER) {
    const quelle=r.hilfeVon ? SCHNITT_BEFEHLSREGISTER.find(s=>s.id===r.hilfeVon) : r;
    for(const h of quelle?.hilfe ?? []) zeilen.set(h.taste+'\n'+h.was,h);
  }
  return [...zeilen.values()].sort((a,b)=>a.reihenfolge-b.reihenfolge).map(({taste,was})=>({taste,was}));
}
