// Findet in Rust-Quelltext die Zeichenketten und die Kommentare.
const BS = String.fromCharCode(92);

/** Die gewoehnlichen Zeichenketten als [Anfang, Ende] samt Anfuehrungszeichen; rohe (r"...") und Zeichen ('a') nicht. */
export function texteInRust(s) { const texte = []; inRust(s, texte); return texte; }

/** Gibt die Kommentare als [Anfang, Ende] zurueck und sammelt nebenbei die Zeichenketten. */
export function inRust(s, texte = []) {
  const k = [], n = s.length;
  let i = 0;
  const roh = /b?r(#*)"/y, zeichen = /'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|[^])|[^\\'])'/y;
  while (i < n) {
    const c = s[i];
    if (c === '/' && s[i + 1] === '/') { let e = s.indexOf('\n', i); if (e < 0) e = n; if (s[e - 1] === '\r') e -= 1; k.push([i, e]); i = e; continue; }
    if (c === '/' && s[i + 1] === '*') {
      let tiefe = 1, e = i + 2;
      while (e < n && tiefe) { if (s[e] === '/' && s[e + 1] === '*') { tiefe += 1; e += 2; } else if (s[e] === '*' && s[e + 1] === '/') { tiefe -= 1; e += 2; } else e += 1; }
      k.push([i, e]); i = e; continue;
    }
    if ((c === 'r' || c === 'b') && !/[\w]/.test(s[i - 1] ?? '')) {
      roh.lastIndex = i;
      const m = roh.exec(s);
      if (m) { const e = s.indexOf('"' + m[1], roh.lastIndex); i = e < 0 ? n : e + 1 + m[1].length; continue; }
    }
    if (c === '"') { const ab = i; i += 1; while (i < n && s[i] !== '"') i += s[i] === BS ? 2 : 1; i += 1; texte.push([ab, i]); continue; }
    if (c === "'") { zeichen.lastIndex = i; if (zeichen.test(s)) { i = zeichen.lastIndex; continue; } }
    i += 1;
  }
  return k;
}
