// Der Tonkreis: die zwölf Töne im Quintenzirkel. Eine Leiter ist darin ein zusammenhängender Bogen, ein Akkord ein
// Vieleck.
import { klasse, leiterVon, tonName, tonartKlassen } from './tonart.js';

const NS = 'http://www.w3.org/2000/svg';
const el = (tag, attr = {}) => { const e = document.createElementNS(NS, tag); for (const [k, v] of Object.entries(attr)) e.setAttribute(k, v); return e; };
/** Platz eines Tons im Quintenzirkel (C oben, im Uhrzeigersinn Quinten). */
export const platzImKreis = (k) => (klasse(k) * 7) % 12;
const punkt = (r, grad) => { const a = (grad - 90) * Math.PI / 180; return [Math.round(r * Math.cos(a) * 100) / 100, Math.round(r * Math.sin(a) * 100) / 100]; };
const bogen = (ri, ra, von, bis) => {
  const [a, b, c, d] = [punkt(ra, von), punkt(ra, bis), punkt(ri, bis), punkt(ri, von)];
  return `M${a}A${ra} ${ra} 0 0 1 ${b}L${c}A${ri} ${ri} 0 0 0 ${d}Z`;
};
/** Die Ecken eines Akkords im Kreis, im Uhrzeigersinn geordnet. */
export function vieleck(toene, r) {
  const plaetze = [...new Set(toene.map(platzImKreis))].sort((a, b) => a - b);
  return plaetze.map((p) => punkt(r, p * 30));
}
const pfadVon = (ecken) => (ecken.length ? `M${ecken.join('L')}${ecken.length > 2 ? 'Z' : ''}` : '');

/**
 * @param {{ waehle: (grundton: number) => void, vorschlag: () => void }} o
 * @returns {{ wurzel: SVGElement, zeige(stand): void, klingt(klassen: Set<number>):
 * void }}
 */
export function baueTonkreis({ waehle }) {
  const RA = 112, RI = 80, RB = 76, BALKEN = 20;
  const wurzel = el('svg', { viewBox: '-116 -116 232 232', class: 'nt-kreis', role: 'radiogroup', 'aria-label': 'Grundton, im Quintenzirkel' });
  const mulde = el('circle', { r: RA + 2, class: 'nt-kreis-mulde' });
  wurzel.append(mulde);
  const teile = [];
  for (let p = 0; p < 12; p++) {
    const k = (p * 7) % 12, g = el('g', { class: 'nt-ton', role: 'radio', tabindex: '-1' });
    const flaeche = el('path', { d: bogen(RI, RA, p * 30 - 14.6, p * 30 + 14.6), class: 'nt-ton-flaeche' });
    const licht = el('path', { d: bogen(RI, RA, p * 30 - 14.6, p * 30 + 14.6), class: 'nt-ton-licht' });
    const [x, y] = punkt((RA + RI) / 2, p * 30), wort = el('text', { x, y, class: 'nt-ton-wort' });
    const balken = el('path', { d: bogen(RB - BALKEN, RB, p * 30 - 9, p * 30 + 9), class: 'nt-ton-balken' });
    g.append(flaeche, licht, wort); wurzel.append(balken, g);
    g.addEventListener('click', () => { waehle(k); g.focus({ preventScroll: true }); });
    g.addEventListener('keydown', (e) => {
      const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: 11, ArrowUp: 11 }[e.key];
      if (d) { e.preventDefault(); e.stopPropagation(); const z = teile[(p + d) % 12]; waehle(z.k); z.g.focus({ preventScroll: true }); }
      else if (e.key === ' ' || e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); waehle(k); }
    });
    teile.push({ p, k, g, wort, balken, an: false });
  }
  const form = el('path', { class: 'nt-kreis-form' }), ecken = el('g', { class: 'nt-kreis-ecken' });
  const mitte = el('circle', { r: 35, class: 'nt-kreis-mitte' });
  const gross = el('text', { x: 0, y: -4, class: 'nt-kreis-name' }), klein = el('text', { x: 0, y: 14, class: 'nt-kreis-leiter' });
  wurzel.append(form, ecken, mitte, gross, klein);
  return {
    wurzel,
    /** `gewichte`: zwölf Anteile (größter = 1), `akkord`: Töne des gewählten Akkords. */
    zeige({ tonart, gewichte, akkord }) {
      const drin = new Set(tonartKlassen(tonart));
      for (const t of teile) {
        const grund = t.k === tonart.grundton, name = tonName(t.k, tonart);
        t.g.setAttribute('aria-checked', String(grund)); t.g.setAttribute('tabindex', grund ? '0' : '-1');
        t.g.dataset.lage = grund ? 'grund' : drin.has(t.k) ? 'drin' : 'draussen';
        t.g.setAttribute('aria-label', `${name}${grund ? ', Grundton' : drin.has(t.k) ? ', in der Leiter' : ''}`);
        if (t.wort.textContent !== name) t.wort.textContent = name;
        const hoch = Math.max(0, Math.min(1, gewichte?.[t.k] ?? 0));
        t.balken.setAttribute('d', bogen(RB - 2 - BALKEN * hoch, RB, t.p * 30 - 9, t.p * 30 + 9));
        t.balken.dataset.drin = String(drin.has(t.k));
      }
      const l = leiterVon(tonart.leiter), klein0 = ['moll', 'harmonischmoll'].includes(l.id);
      gross.textContent = klein0 ? tonName(tonart.grundton, tonart).toLowerCase() : tonName(tonart.grundton, tonart);
      klein.textContent = l.kurz;
      const e = vieleck(akkord ?? [], RB - 1), d = pfadVon(e);
      form.setAttribute('d', d);
      ecken.replaceChildren(...e.map(([cx, cy]) => el('circle', { cx, cy, r: 3.2 })));
    },
    /** Welche Töne gerade klingen; schreibt nur, was sich ändert. */
    klingt(klassen) {
      for (const t of teile) { const an = klassen.has(t.k); if (an !== t.an) { t.an = an; t.g.dataset.klingt = String(an); } }
    },
  };
}
