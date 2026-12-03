// Runs before the first paint, so the panel never shows the light theme for an instant on a dark Mac.
// The app saves the chosen theme here. Without a saved choice, the system decides.
(function () {
  var saved = null;
  try {
    saved = localStorage.getItem("lazy-worker-theme");
  } catch (error) {
    // Storage can be unavailable. The system theme is the answer then.
  }
  var dark = saved === "dark" || (saved !== "light" && matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  // A window of the app on a Mac is transparent over the system glass (`panel::adopt`), so the page draws a tint, not a
  // canvas. The browser preview has no glass behind it and keeps its canvas.
  if (window.__TAURI_INTERNALS__ && /Macintosh/.test(navigator.userAgent)) document.documentElement.dataset.glass = "";
  // How much of the desktop shows through: the opacity of the tint in percent, 15 to 98, chosen in Settings.
  try {
    var level = Number(localStorage.getItem("lazy-worker-glass"));
    if (level >= 15 && level <= 98) document.documentElement.style.setProperty("--glass-alpha", String(level / 100));
  } catch (error) {
    // The default tint, then.
  }
})();
