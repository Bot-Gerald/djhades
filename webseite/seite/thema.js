// Hell oder dunkel kommt im Anhang der Adresse mit (`#hell`), denn gespeichert wird nichts. Steht im Kopf jeder Seite, damit nichts aufblitzt.
(() => {
  const [art, wo] = location.hash.slice(1).split('/');
  if (art === 'hell') document.documentElement.dataset.thema = 'hell';
  addEventListener('DOMContentLoaded', () => {
    // Name, Anschrift und Mail sind ein Bild. Hier bekommt das Vorleseprogramm den Text, und die Mail wird erst beim Hingehen ein Link.
    for (const e of document.querySelectorAll('[data-a]')) {
      const wort = new TextDecoder().decode(Uint8Array.from(atob(e.dataset.a), (z) => z.charCodeAt(0))); e.setAttribute('aria-label', wort);
      if (e.nodeName === 'A') for (const w of ['pointerenter', 'pointerdown', 'focus']) e.addEventListener(w, () => { e.href = e.classList.contains('telefon') ? `tel:${wort.replace(/[^+\d]/g, '')}` : `mailto:${wort}`; });
    }
    if (art === 'hell' && document.querySelector('.blatt')) for (const a of document.querySelectorAll('a[href]')) if (a.origin === location.origin) a.hash = 'hell';
    if (wo !== undefined || art === 'hell') { document.getElementById(wo)?.scrollIntoView({ behavior: 'instant' }); if (!document.querySelector('.blatt')) history.replaceState(null, '', location.pathname); }
  });
})();
