// `chrome.webview` auf dem Mac: dieselbe kleine Schnittstelle, die WebView2 der Seite unter Windows gibt. So weiß die Oberfläche nicht, in
// welchem Fenster sie steht.
(zoom) => {
  const draht = globalThis.webkit?.messageHandlers?.hades;
  if (!draht || globalThis.chrome?.webview) return;
  const sende = (nachricht, namen) => draht.postMessage(JSON.stringify({ nachricht, namen }));
  // Das Fenster antwortet nur der obersten Seite. Eine im Rahmen, der Schnitt, spricht durch deren Brücke.
  const webview = globalThis === top ? Object.assign(new EventTarget(), {
    zoom,
    postMessage: (nachricht) => sende(nachricht, []),
    // Eine Datei weiß nicht, wo sie liegt. Das Fenster sucht ihren Namen in der Zwischenablage des Zugs, dort stehen die Orte.
    postMessageWithAdditionalObjects: (nachricht, dateien) => sende(nachricht, Array.from(dateien, (d) => d.name)),
  }) : top.chrome.webview;
  globalThis.chrome = { ...globalThis.chrome, webview };

  // Kneifen am Trackpad: Chrome macht daraus ein Rad mit Strg, und darauf hört die Oberfläche (`ui/js/tasten-system.js`).
  let mass = 1;
  addEventListener('gesturestart', (e) => { mass = 1; e.preventDefault(); }, true);
  addEventListener('gesturechange', (e) => {
    e.preventDefault();
    const { clientX, clientY } = e, deltaY = -100 * Math.log(e.scale / mass);
    mass = e.scale;
    if (deltaY) e.target.dispatchEvent(new WheelEvent('wheel', { deltaY, ctrlKey: true, clientX, clientY, bubbles: true, cancelable: true }));
  }, true);

  // Zwei Zahlen wie in Chrome, daran erkennt die Oberfläche ihren Zoom (`ui/js/pult-lupe.js`). `devicePixelRatio` ist dort der Schirm mal der
  // Zoom, in WebKit erst ab macOS 26.4; die Medienabfrage nennt in jeder Fassung den Schirm allein.
  const fein = matchMedia('(min-resolution: 2dppx)');
  const nenne = (name, get) => Object.defineProperty(globalThis, name, { get, configurable: true, enumerable: true });
  nenne('devicePixelRatio', () => (fein.matches ? 2 : 1) * webview.zoom);
  nenne('outerWidth', () => Math.round(top.innerWidth * webview.zoom));
}
