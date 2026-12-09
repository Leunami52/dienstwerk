import "./styles/pico.min.css";
import "./styles/app.css";
import "./styles/desktop.css";
import { mount } from "svelte";
import App from "./App.svelte";
import { reportError } from "./lib/errors.svelte";
import { applyZoom, savedZoom } from "./lib/shortcuts";
import { initTheme } from "./lib/theme";

initTheme();
applyZoom(savedZoom());

// Nothing may fail silently: unexpected errors are shown in the window (and logged by the Rust side).
window.addEventListener("error", (e) => reportError(e.error ?? e.message));
window.addEventListener("unhandledrejection", (e) => reportError(e.reason));

const target = document.getElementById("app");
if (target) {
  mount(App, { target });
}
