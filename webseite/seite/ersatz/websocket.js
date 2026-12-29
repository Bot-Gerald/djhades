// Steht auf der Seite an der Stelle von `ui/js/websocket.js`: Es gibt keine Engine, mit der man sich verbindet.
const hoerer = new Set();
export const Zustand = Object.freeze({ VERBINDE: 'verbinde', VERBUNDEN: 'verbunden', GETRENNT: 'getrennt' });
export const token = () => '';
export const sendeBefehl = () => true;
export const verbinde = () => ({ sende: () => true, schliesse() {}, epoche: 0 });
export function beobachteEreignisse(fn) { hoerer.add(fn); return () => hoerer.delete(fn); }
export function melde(ereignis) { for (const fn of hoerer) fn(ereignis); }
