// Dienstwerk – small progressive enhancements. Everything also works without JavaScript.
(function () {
  "use strict";
  const csrf = document.querySelector('meta[name="csrf-token"]')?.content || "";

  // Date and time fields: always TT.MM.JJJJ and 24-hour HH:MM, independent of the browser's language.
  // Shorthand is completed when leaving the field: "6.1." → 06.01.<this year>, "6.1.25" → 06.01.2025, "930" → 09:30.
  const pad = (n) => String(n).padStart(2, "0");
  const normDate = (value) => {
    const s = value.trim();
    let m = s.match(/^(\d{1,2})\.(\d{1,2})\.?(\d{2}|\d{4})?$/);
    if (m) {
      const year = m[3] ? (m[3].length === 2 ? "20" + m[3] : m[3]) : String(new Date().getFullYear());
      return `${pad(m[1])}.${pad(m[2])}.${year}`;
    }
    m = s.match(/^(\d{4})-(\d{2})-(\d{2})$/);
    return m ? `${m[3]}.${m[2]}.${m[1]}` : value;
  };
  const normTime = (value) => {
    const s = value.trim().toLowerCase().replace("uhr", "").trim();
    let m = s.match(/^(\d{1,2})[:.h](\d{2})$/) || s.match(/^(\d{1,2})(\d{2})$/);
    if (m) return `${pad(m[1])}:${m[2]}`;
    m = s.match(/^(\d{1,2})$/);
    return m ? `${pad(m[1])}:00` : value;
  };
  for (const input of document.querySelectorAll("input.time-de")) {
    input.addEventListener("change", () => { input.value = normTime(input.value); });
  }
  for (const input of document.querySelectorAll("input.date-de")) {
    input.addEventListener("change", () => { input.value = normDate(input.value); });
    // Calendar button: the browser's own date picker, result written back in German format.
    const wrap = document.createElement("span");
    wrap.className = "date-wrap";
    input.parentNode.insertBefore(wrap, input);
    const picker = Object.assign(document.createElement("input"), { type: "date", tabIndex: -1, className: "date-picker" });
    picker.setAttribute("aria-hidden", "true");
    const button = Object.assign(document.createElement("button"), { type: "button", className: "date-btn", title: "Kalender öffnen" });
    button.setAttribute("aria-label", "Kalender öffnen");
    button.innerHTML = '<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><rect x="3" y="5" width="18" height="16" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M3 10h18M8 3v4M16 3v4" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>';
    wrap.append(input, button, picker);
    button.addEventListener("click", () => {
      const m = input.value.match(/^(\d{2})\.(\d{2})\.(\d{4})$/);
      picker.value = m ? `${m[3]}-${m[2]}-${m[1]}` : "";
      try { picker.showPicker(); } catch (_) { picker.focus(); picker.click(); }
    });
    picker.addEventListener("change", () => {
      if (!picker.value) return;
      const [y, mo, d] = picker.value.split("-");
      input.value = `${d}.${mo}.${y}`;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new Event("change", { bubbles: true }));
      input.focus();
    });
  }

  // Quick entry: choosing a venue pre-fills fee, start time and payer (unless edited by hand).
  const entry = document.getElementById("erfassen-form");
  const venueData = document.getElementById("venue-data");
  if (entry && venueData) {
    const data = JSON.parse(venueData.textContent);
    const touched = new Set();
    for (const name of ["fee", "start_time", "payer_id", "settlement"]) {
      const el = entry.elements[name];
      if (el) for (const ev of ["input", "change"]) el.addEventListener(ev, () => touched.add(name));
    }
    entry.elements.venue_id?.addEventListener("change", (ev) => {
      const v = data[ev.target.value];
      if (!v) return;
      if (!touched.has("fee")) entry.elements.fee.value = v.fee;
      if (!touched.has("start_time")) entry.elements.start_time.value = v.time || "";
      if (!touched.has("payer_id") && entry.elements.payer_id) entry.elements.payer_id.value = v.payer_id;
      if (!touched.has("settlement") && entry.elements.settlement) entry.elements.settlement.value = v.settlement;
    });
  }

  // Live warnings (duplicate, future date, daily/yearly limit) while filling in a form.
  for (const form of document.querySelectorAll("form[data-check]")) {
    const out = form.querySelector(".live-warnings");
    if (!out) continue;
    let timer;
    form.addEventListener("change", () => {
      clearTimeout(timer);
      timer = setTimeout(async () => {
        try {
          const resp = await fetch(form.dataset.check, {
            method: "POST", body: new FormData(form), headers: { "X-CSRF-Token": csrf },
          });
          if (!resp.ok) return;
          const { warnings } = await resp.json();
          out.replaceChildren(...warnings.map((w) => Object.assign(document.createElement("li"), { textContent: w })));
          out.hidden = warnings.length === 0;
        } catch (_) { /* offline or server stopped – ignore */ }
      }, 200);
    });
  }

  // Remember whether a form has unsaved input (used before auto-reloading).
  for (const form of document.querySelectorAll("form[data-track]")) {
    form.addEventListener("input", () => { form.dataset.dirty = "1"; });
    form.addEventListener("submit", () => { delete form.dataset.dirty; });
  }

  // Report this tab to the local server, which stops once no tab is left (closing the browser ends Dienstwerk).
  const watch = document.querySelector('meta[name="tab-watch"]');
  if (watch) {
    let tab = "";
    try {
      tab = sessionStorage.getItem("dienstwerk-tab") || "";
      if (!tab) { tab = Math.random().toString(36).slice(2) + Date.now().toString(36); sessionStorage.setItem("dienstwerk-tab", tab); }
    } catch (_) { tab = Math.random().toString(36).slice(2); }
    const body = () => { const f = new FormData(); f.append("tab", tab); f.append("csrf_token", csrf); return f; };
    const alive = () => fetch("/tab/alive", { method: "POST", body: body(), keepalive: true }).catch(() => {});
    alive();
    setInterval(alive, (Number(watch.content) || 20) * 1000);
    document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") alive(); });
    window.addEventListener("pageshow", (e) => { if (e.persisted) alive(); });   // back from the browser cache
    window.addEventListener("pagehide", () => { navigator.sendBeacon("/tab/bye", body()); });
  }

  // Coming back to the tab: pick up changes made on other devices.
  document.addEventListener("visibilitychange", async () => {
    if (document.visibilityState !== "visible") return;
    try {
      const resp = await fetch("/sync/auto", { method: "POST", headers: { "X-CSRF-Token": csrf } });
      if (!resp.ok) return;
      const { changed } = await resp.json();
      if (!changed) return;
      if (document.querySelector('form[data-dirty="1"]')) {
        document.getElementById("reload-banner").hidden = false;
      } else {
        location.reload();
      }
    } catch (_) { /* ignore */ }
  });


  // Selection lists (requests, payments): a group checkbox toggles its rows; show the running sum.
  for (const form of document.querySelectorAll("form[data-select-groups]")) {
    const amount = form.dataset.sumTarget ? document.getElementById(form.dataset.sumTarget) : null;
    let amountTouched = amount ? amount.value !== "" : true;
    if (amount) amount.addEventListener("input", () => { amountTouched = true; });
    const display = form.querySelector("[data-sum-display]");
    const fmt = (cents) => (cents / 100).toLocaleString("de-AT", { minimumFractionDigits: 2 }) + " €";
    const update = () => {
      for (const group of form.querySelectorAll(".select-group")) {
        const boxes = [...group.querySelectorAll('input[name="service_id"]')];
        const toggle = group.querySelector("[data-group-toggle]");
        if (toggle && boxes.length) {
          const n = boxes.filter((b) => b.checked).length;
          toggle.checked = n === boxes.length;
          toggle.indeterminate = n > 0 && n < boxes.length;
        }
      }
      const checked = [...form.querySelectorAll('input[name="service_id"]:checked')];
      const cents = checked.reduce((sum, b) => sum + Number(b.dataset.cents || 0), 0);
      if (display) display.textContent = checked.length ? `${checked.length} Dienste, ${fmt(cents)}` : "–";
      if (amount && !amountTouched) amount.placeholder = checked.length ? fmt(cents).replace(" €", "") + " (= Summe)" : "= Summe der Auswahl";
    };
    form.addEventListener("change", (ev) => {
      if (ev.target.matches("[data-group-toggle]")) {
        const group = ev.target.closest(".select-group");
        for (const b of group.querySelectorAll('input[name="service_id"]')) b.checked = ev.target.checked;
      }
      update();
    });
    update();
  }

  // "Fill in" links on the settings page.
  for (const link of document.querySelectorAll("[data-fill]")) {
    link.addEventListener("click", (ev) => {
      ev.preventDefault();
      const target = document.getElementById(link.dataset.target);
      if (target) target.value = link.dataset.fill;
    });
  }
})();
