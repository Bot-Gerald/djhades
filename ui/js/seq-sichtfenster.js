/** Reine Geometrie: Modell und Auswahl bleiben vollständig. */
export function seqSichtfenster({left, top, width, height, step, row, keys, ruler}) {
  const start = Math.max(0, left - 64) / step;
  const end = Math.max(0, left + width - keys + 64) / step;
  const firstRow = Math.max(0, Math.floor(top / row) - 2);
  const lastRow = Math.min(127, Math.ceil((top + height - ruler) / row) + 2);
  return {start, end, low:127-lastRow, high:127-firstRow, step};
}

export function seqNoteImFenster(note, view) {
  // Sehr kurze Noten sind mindestens acht Pixel breit.
  return note.schritt < view.end && note.schritt + Math.max(note.dauer, 8/view.step) > view.start
    && note.pitch >= view.low && note.pitch <= view.high;
}

export function seqVelocityImFenster(note, view) {
  // Der Anschlagknopf sitzt am Anfang, auch bei einer langen Note.
  return note.schritt < view.end && note.schritt + 12/view.step > view.start;
}

export function seqLinealImFenster(steps, view) {
  // Im eingepassten 160-Takt-Muster keine Tausende unsichtbar schmaler Spans.
  let stride = 1;
  while (stride * view.step < 32) stride *= 4;
  const marks = [];
  for (let s = Math.floor(view.start / stride) * stride; s < Math.min(steps, view.end); s += stride) {
    marks.push({step:s, width:Math.min(stride, steps-s)*view.step});
  }
  return marks;
}
