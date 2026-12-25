// Copyright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// X-Now — High-performance desktop client for X (https://github.com/benedictusrey/X-Now)
// Licensed under the MIT License.

// X-Now Settings and About: one window over X, with its sections on the left. The
// native store (settings.json) is the source of truth. Changes show at once, then
// save in order; a rejected value reverts the screen and shows why.
(function () {
  if (window.__xnowSettingsInstalled) return;
  window.__xnowSettingsInstalled = true;

  // Both are filled in by the native side (`helper_script` in lib.rs).
  const BRAND_ICON = "__XNOW_BRAND_ICON__";
  const VERSION = "__XNOW_VERSION__";
  const REPO = "https://github.com/benedictusrey/X-Now";
  const AUTHOR = "https://github.com/benedictusrey";
  const LOAD_RETRY_MS = 500;
  const LOAD_RETRIES = 10;

  const { invoke, el, icon, trapFocus } = window.__xnowTools;
  const state = { view: null, open: false, section: "window", lastFocus: null, releaseFocus: null };
  const controls = [];
  const reducedMotion = window.matchMedia?.("(prefers-reduced-motion: reduce)");

  // ── Quiet hours ──────────────────────────────────────────────────────────
  // Local time is only known to the page, so the schedule is evaluated here.
  // The native side stores the window and never needs to know it is active.
  function quietWindow(s) {
    if (!s || s.quietMode === "off") return null;
    if (s.quietMode === "nights") return [23 * 60, 7 * 60];
    return [s.quietStart, s.quietEnd];
  }

  function quietActive(s, date = new Date()) {
    const span = quietWindow(s);
    if (!span) return false;
    const [start, end] = span;
    if (start === end) return false;
    const now = date.getHours() * 60 + date.getMinutes();
    // A window that crosses midnight (e.g. 23:00 to 07:00) wraps around.
    return start < end ? now >= start && now < end : now >= start || now < end;
  }
  window.__xnowQuietActive = quietActive;

  // Times to read follow the user's 12 or 24 hour clock, like the time fields do.
  const showTime = minutes => new Date(2000, 0, 1, 0, minutes).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  function clock(minutes) {
    const pad = n => String(n).padStart(2, "0");
    return `${pad(Math.floor(minutes / 60))}:${pad(minutes % 60)}`;
  }

  function enforceQuiet() {
    if (!quietActive(window.__xnowSettings)) return;
    document.querySelectorAll("video, audio").forEach(media => {
      if (!media.paused) media.pause();
      media.muted = true;
    });
  }

  // Blocks autoplay while quiet hours are active. Capture phase, because
  // `play` does not bubble.
  document.addEventListener("play", event => {
    const media = event.target;
    if (!(media instanceof HTMLMediaElement) || !quietActive(window.__xnowSettings)) return;
    media.muted = true;
    media.pause();
  }, true);
  setInterval(() => {
    if (document.hidden || !window.__xnowSettings || window.__xnowSettings.quietMode === "off") return;
    enforceQuiet();
  }, 15000);

  // ── Applying settings to the page ────────────────────────────────────────
  // One attribute carries the motion choice. "System" follows the OS preference,
  // so the stylesheet needs a single rule for "reduce".
  function applyToPage(view) {
    const root = document.documentElement;
    const reduce = view.motion === "reduce" || (view.motion !== "full" && Boolean(reducedMotion?.matches));
    if (reduce) root.dataset.xnowMotion = "reduce";
    else if (view.motion === "full") root.dataset.xnowMotion = "full";
    else delete root.dataset.xnowMotion;
    root.toggleAttribute("data-xnow-focus", Boolean(view.focusLayout));
    enforceQuiet();
    window.dispatchEvent(new Event("xnow:settings-applied"));
  }
  const reapply = () => { if (state.view) applyToPage(state.view); };
  reducedMotion?.addEventListener?.("change", reapply);
  window.addEventListener("xnow:page-rebuilt", () => {
    if (sheet && !sheet.isConnected) document.body?.append(scrim, sheet);
    reapply();
  });

  // Writes and native refreshes serialize on one queue; `writeSeq` prevents
  // an earlier get_settings reply from overwriting a newer optimistic write.
  let writes = Promise.resolve();
  let writeSeq = 0;

  async function loadSettings(retries = LOAD_RETRIES, seqAtStart = writeSeq) {
    try {
      const view = await invoke("get_settings");
      if (seqAtStart !== writeSeq) return;
      state.view = view;
      window.__xnowSettings = view;
      applyToPage(view);
      if (state.open) render();
    } catch (error) {
      // The bridge can arrive after this script runs; retry briefly.
      if (retries > 0) {
        setTimeout(() => loadSettings(retries - 1, seqAtStart), LOAD_RETRY_MS);
      } else {
        console.warn("X-Now could not load settings:", error);
      }
    }
  }

  function save(patch) {
    // Nothing is loaded yet, so the screen shows no real value to change.
    if (!state.view) return writes;
    writeSeq += 1;
    Object.assign(state.view, patch);
    applyToPage(state.view);
    render();
    writes = writes.then(() => write(patch));
    return writes;
  }

  async function write(patch) {
    const seq = writeSeq;
    try {
      const view = await invoke("update_settings", { patch });
      if (seq !== writeSeq) return;
      state.view = view;
      window.__xnowSettings = view;
      applyToPage(view);
      render();
    } catch (error) {
      window.showToast?.(String(error?.message || error), "error");
      await loadSettings(0, writeSeq);
    }
  }

  // ── DOM helpers ──────────────────────────────────────────────────────────
  // X keeps its own Background in the night_mode cookie (0 = Default, 1 = Dim,
  // 2 = Lights out). Before X has set one, the page colour answers.
  function readXTheme() {
    const value = (document.cookie.match(/(?:^|;\s*)night_mode=(\d)/) || [])[1];
    const light = value ? value === "0" : document.documentElement.dataset.xnowTheme === "light";
    return light ? "light" : "dark";
  }

  // Waits until test() returns a truthy value, or gives up after ms.
  async function until(test, ms) {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      const value = test();
      if (value) return value;
      await new Promise(resolve => setTimeout(resolve, 60));
    }
    return null;
  }

  // X applies its Background from its Display page. X-Now opens that page inside the
  // same document, clicks the matching radio, and goes back, so nothing reloads. X
  // writes the cookie itself. A plain click() on the radio is ignored; the click has
  // to land on the element under the radio's centre.
  let themeBusy = false;
  async function writeXTheme(theme) {
    if (themeBusy) return;
    themeBusy = true;
    const home = location.pathname;
    const want = theme === "light" ? "rgb(255, 255, 255)" : "rgb(0, 0, 0)";
    // The Background group is the one with two or three choices, light first and
    // black last. Its labels are translated, so they cannot identify it.
    const backgroundRadio = () => {
      const radios = Array.from(document.querySelectorAll('[role="radiogroup"]:not(.xnow-ui *)'))
        .map(group => group.querySelectorAll('[role="radio"]'))
        .find(found => found.length === 2 || found.length === 3);
      return radios?.[theme === "light" ? 0 : radios.length - 1];
    };
    let applied = false;
    try {
      history.pushState({}, "", "/settings/display");
      window.dispatchEvent(new PopStateEvent("popstate", { state: history.state }));
      const radio = await until(backgroundRadio, 4000);
      if (radio) {
        const box = radio.getBoundingClientRect();
        // Our own overlay sits over X's controls while the panel is open. Let the hit
        // test see through it, or the click would land on the scrim and close the panel.
        const overlays = [document.getElementById("xnow-settings-scrim"), document.getElementById("xnow-settings")].filter(Boolean);
        overlays.forEach(node => { node.style.pointerEvents = "none"; });
        const hit = document.elementFromPoint?.(box.left + box.width / 2, box.top + box.height / 2) || radio;
        overlays.forEach(node => { node.style.pointerEvents = ""; });
        hit.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, view: window }));
        applied = Boolean(await until(() => getComputedStyle(document.body).backgroundColor === want, 3000));
      }
      history.back();
      await until(() => location.pathname === home, 4000);
    } finally {
      themeBusy = false;
      window.__xnowReportThemeBackground?.();
      render();
    }
    if (!applied) window.showToast?.("X did not change its Background. Try again.", "error");
  }

  function control(node) {
    controls.push(node);
    return node;
  }

  function switchControl(key, label) {
    const button = el("button", "xnow-switch");
    button.type = "button";
    button.setAttribute("role", "switch");
    button.setAttribute("aria-label", label);
    button.addEventListener("click", () => save({ [key]: !state.view?.[key] }));
    button.sync = () => button.setAttribute("aria-checked", String(Boolean(state.view?.[key])));
    return control(button);
  }

  // Shows the state but cannot change it from the page (system configuration).
  function readOnlySwitch(key, label) {
    const button = switchControl(key, label);
    button.disabled = true;
    return button;
  }

  function fillPercent(input) {
    const min = Number(input.min);
    const max = Number(input.max);
    return ((Number(input.value) - min) / (max - min)) * 100;
  }

  function rangeControl(key, min, max, label, suffix) {
    const wrap = el("div", "xnow-range");
    const input = el("input");
    input.type = "range";
    input.min = String(min);
    input.max = String(max);
    input.step = "1";
    input.setAttribute("aria-label", label);
    const out = el("output", "xnow-range-value");
    const paint = () => input.style.setProperty("--p", `${fillPercent(input)}%`);
    input.addEventListener("input", () => {
      out.textContent = `${input.value}${suffix}`;
      paint();
    });
    input.addEventListener("change", () => save({ [key]: Number(input.value) }));
    wrap.append(input, out);
    wrap.sync = () => {
      const value = state.view?.[key] ?? min;
      input.value = String(value);
      out.textContent = `${value}${suffix}`;
      paint();
    };
    return control(wrap);
  }

  // One tab stop per group. Arrow keys move the selection, as they do in every
  // native radio group. `draw` fills a button that shows more than its name.
  function choice(key, options, label, { read, write, className = "xnow-seg", draw } = {}) {
    const pick = write ?? (value => save({ [key]: value }));
    const current = read ?? (() => state.view?.[key]);
    const group = el("div", className);
    group.setAttribute("role", "radiogroup");
    group.setAttribute("aria-label", label);
    const buttons = options.map(([value, text]) => {
      const button = el("button");
      button.type = "button";
      button.setAttribute("role", "radio");
      if (draw) button.append(draw(value));
      button.append(text);
      button.addEventListener("click", () => pick(value));
      group.append(button);
      return [value, button];
    });
    group.addEventListener("keydown", event => {
      const step = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[event.key];
      if (!step) return;
      event.preventDefault();
      const at = buttons.findIndex(([, button]) => button === document.activeElement);
      const [value, next] = buttons[(at + step + buttons.length) % buttons.length];
      next.focus();
      pick(value);
    });
    group.sync = () => {
      const selected = current();
      const known = buttons.some(([value]) => value === selected);
      buttons.forEach(([value, button], index) => {
        const on = value === selected;
        button.setAttribute("aria-checked", String(on));
        // A group without a selection can still be reached with Tab.
        button.tabIndex = on || (!known && index === 0) ? 0 : -1;
      });
    };
    return control(group);
  }

  function timeControl(key, label) {
    const input = el("input", "xnow-time");
    input.type = "time";
    input.setAttribute("aria-label", label);
    input.addEventListener("change", () => {
      const [hours, minutes] = input.value.split(":").map(Number);
      if (Number.isFinite(hours) && Number.isFinite(minutes)) {
        save({ [key]: hours * 60 + minutes });
      } else {
        render(); // a cleared field goes back to the saved time
      }
    });
    input.sync = () => {
      const minutes = state.view?.[key] ?? 0;
      input.value = clock(minutes);
    };
    return control(input);
  }

  // A row: label and description on the left, the control on the right. Clicking
  // the text of a switch works too.
  let rowCount = 0;
  function row(label, description, node) {
    const wrapper = el("div", "xnow-row");
    const isSwitch = node.getAttribute("role") === "switch";
    const text = el(isSwitch ? "label" : "div", "xnow-row-text");
    if (isSwitch) {
      node.id = `xnow-set-${rowCount += 1}`;
      text.htmlFor = node.id;
    }
    text.append(el("span", "xnow-row-label", label), el("span", "xnow-row-desc", description));
    wrapper.append(text, node);
    return wrapper;
  }

  // Rebuilt only when the history changes. Rebuilding on every save would drop
  // keyboard focus from the "Show in folder" button.
  const savedAt = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
  function savedList() {
    const list = el("div", "xnow-saved");
    list.sync = () => {
      const items = state.view?.history ?? [];
      const key = items.map(item => `${item.path}@${item.savedAt}`).join("|");
      if (list.dataset.key === key) return;
      list.dataset.key = key;
      list.replaceChildren();
      if (!items.length) {
        list.append(el("p", "xnow-empty", "Nothing saved yet. Right-click a photo or video on X, or open the Downloader."));
        return;
      }
      items.forEach(item => {
        const line = el("div", "xnow-saved-item");
        const text = el("div", "xnow-row-text");
        const name = item.path.split(/[\\/]/).pop();
        text.append(
          el("div", "xnow-row-label xnow-ellipsis", name),
          el("div", "xnow-row-desc", `${{ video: "Video", audio: "Audio" }[item.kind] || "Image"}, ${savedAt.format(item.savedAt * 1000)}`)
        );
        const reveal = el("button", "xnow-pill", "Show in folder");
        reveal.type = "button";
        reveal.addEventListener("click", () => {
          invoke("open_saved_folder", { path: item.path }).catch(error => {
            window.showToast?.(String(error?.message || error), "error");
          });
        });
        line.append(text, reveal);
        list.append(line);
      });
    };
    return control(list);
  }

  // The day as a ruler: the quiet hours are filled, and a line marks the time now.
  // A window that crosses midnight shows as two pieces.
  function dayRuler() {
    const wrap = el("div", "xnow-day");
    wrap.setAttribute("aria-hidden", "true");
    const bar = el("div", "xnow-day-bar");
    const pieces = [el("span", "xnow-day-quiet"), el("span", "xnow-day-quiet")];
    const now = el("span", "xnow-day-now");
    bar.append(...pieces, now);
    const hours = el("div", "xnow-day-hours");
    [0, 6, 12, 18, 24].forEach(hour => hours.append(el("span", null, showTime(hour * 60))));
    wrap.append(bar, hours);
    wrap.sync = () => {
      const [start, end] = quietWindow(state.view) ?? [0, 0];
      const spans = start <= end ? [[start, end], [0, 0]] : [[0, end], [start, 1440]];
      pieces.forEach((piece, index) => {
        const [from, to] = spans[index];
        piece.hidden = from === to;
        piece.style.left = `${from / 14.4}%`;
        piece.style.right = `${100 - to / 14.4}%`;
      });
      const date = new Date();
      now.style.left = `${(date.getHours() * 60 + date.getMinutes()) / 14.4}%`;
    };
    return control(wrap);
  }

  // A small picture of X in the theme it stands for.
  function themePicture(theme) {
    const picture = el("span", `xnow-theme-picture is-${theme}`);
    picture.append(el("i"), el("i"), el("i"));
    return picture;
  }

  const FEATURES = [
    ["X-Now Downloader", "Photos, videos, GIFs, sound and text from any post you can see. Open it from the left panel or with Ctrl+Shift+D."],
    ["Saving from the page", "Right-click a photo or video to save it to Downloads, X-Now."],
    ["Image viewer", "Ctrl+click a photo to zoom and move it."],
    ["Quiet hours", "Mutes and pauses video at night, or in hours you choose."],
    ["While minimized", "Pauses video, mutes sound and puts the page to sleep."],
    ["Tray menu", "Show or hide X-Now, open X's pages, refresh and zoom."],
    ["Links", "Links that leave X open in your default browser."]
  ];

  function link(label, url) {
    const node = el("a", "xnow-link", label);
    node.href = url;
    node.addEventListener("click", event => {
      event.preventDefault();
      event.stopImmediatePropagation();
      invoke("open_external_url", { url }).catch(() => window.open(url, "_blank", "noopener,noreferrer"));
    });
    return node;
  }

  function aboutNodes() {
    const masthead = el("div", "xnow-about-mast");
    const brand = el("img");
    brand.src = BRAND_ICON;
    brand.alt = "";
    const words = el("div");
    words.append(
      el("p", "xnow-about-name", "X-Now"),
      el("p", "xnow-about-version", `Version ${VERSION}`),
      el("p", "xnow-about-line", "The X you know, with desktop superpowers.")
    );
    masthead.append(brand, words);

    const features = el("dl", "xnow-about-features");
    FEATURES.forEach(([name, text]) => features.append(el("dt", null, name), el("dd", null, text)));

    const credit = el("p", "xnow-about-credit", "Made by ");
    credit.append(link("Benedictus Reynaldo Hartanto (@benedictusrey)", AUTHOR), ". Free and open source under the MIT licence.");
    const links = el("div", "xnow-about-links");
    links.append(link("Source code", REPO), link("Release notes", `${REPO}/releases`));
    return [masthead, features, credit, links];
  }

  function quietNodes() {
    const custom = el("div", "xnow-row");
    custom.setAttribute("data-quiet-custom", "");
    const text = el("div", "xnow-row-text");
    text.append(el("span", "xnow-row-label", "Your hours"), el("span", "xnow-row-desc", "They may run past midnight."));
    const times = el("div", "xnow-times");
    times.append(timeControl("quietStart", "Quiet hours start"), el("span", null, "to"), timeControl("quietEnd", "Quiet hours end"));
    custom.append(text, times);
    custom.sync = () => { custom.hidden = state.view?.quietMode !== "custom"; };
    control(custom);
    const now = el("p", "xnow-quiet-now");
    now.setAttribute("role", "status");
    now.sync = () => {
      now.textContent = quietActive(state.view)
        ? "Quiet hours are on right now. Video is muted and paused."
        : state.view?.quietMode === "off" ? "Quiet hours are off. Video plays as usual." : "Quiet hours are not running right now.";
    };
    control(now);
    return [
      dayRuler(),
      now,
      row("Schedule", `Nights means ${showTime(1380)} to ${showTime(420)}.`,
        choice("quietMode", [["off", "Off"], ["nights", "Nights"], ["custom", "Custom"]], "Quiet hours")),
      custom
    ];
  }

  // id, name in the list, icon, one line under the title, content, and a short
  // value for the list, so the state of X-Now reads at a glance.
  const SECTIONS = [
    ["window", "Window", "window", "How X-Now sits on your desktop.", () => [
      row("X-Now title bar", "X fills the whole window and its top edge moves it. Off brings back the Windows title bar.", switchControl("borderless", "X-Now title bar")),
      row("Hide to tray on close", "X-Now keeps running in the tray. Off means closing quits.", switchControl("closeToTray", "Hide to tray on close")),
      row("Keep on top", "Stays above your other windows.", switchControl("alwaysOnTop", "Keep on top")),
      row("Start when you sign in", "Change this in the X-Now tray menu.", readOnlySwitch("launchAtLogin", "Start when you sign in"))
    ]],
    ["minimized", "While minimized", "minimize", "What happens when X-Now is out of sight.", () => [
      row("Pause video", "Video stops while the window is hidden.", switchControl("pauseOnMinimize", "Pause video")),
      row("Mute sound", "Sound returns when you open the window.", switchControl("muteOnMinimize", "Mute sound")),
      row("Sleep the page", "Frees most of its memory. The feed waits for you.", switchControl("sleepOnMinimize", "Sleep the page"))
    ]],
    ["quiet", "Quiet hours", "moon", "Hours of the day when video stays silent and paused.", quietNodes,
      view => (quietActive(view) ? "On now" : view.quietMode === "off" ? "Off" : showTime(quietWindow(view)[0]))],
    ["media", "Media", "speaker", "How loud videos start, and how they are saved.", () => [
      row("Feed video volume", "Videos in your feed.", rangeControl("feedVolume", 0, 100, "Feed video volume", "%")),
      row("Opened video volume", "A video you open on its own.", rangeControl("standaloneVolume", 0, 100, "Opened video volume", "%")),
      row("Unmute videos when X-Now is active", "Videos play with sound while X-Now is in front.", switchControl("unmuteWhenActive", "Unmute videos when X-Now is active")),
      row("Open Cobalt when a video can't be saved", "Copies the post link and opens cobalt.tools in your browser.", switchControl("cobaltFallback", "Open Cobalt when a video can't be saved"))
    ]],
    ["saved", "Saved media", "folder", "Your latest saves in Downloads, X-Now.", () => [savedList()],
      view => (view.history?.length ? String(view.history.length) : "")],
    ["display", "Display", "display", "How X looks and moves.", () => [
      row("Theme", "This changes X's own Display setting.",
        choice("theme", [["light", "Light"], ["dark", "Dark"]], "Theme", { read: readXTheme, write: writeXTheme, className: "xnow-themes", draw: themePicture })),
      row("Zoom", "The size of everything on X.", rangeControl("zoomPercent", 50, 300, "Zoom", "%")),
      row("Motion", "System follows Windows.",
        choice("motion", [["system", "System"], ["reduce", "Reduce"], ["full", "Full"]], "Motion")),
      row("Focus layout", "Hides trends and promotions in the right column.", switchControl("focusLayout", "Focus layout"))
    ], view => `${view.zoomPercent}%`],
    ["about", "About", "about", "", aboutNodes]
  ];

  // Hallmark: app screen, X's own black, dim and light palettes from x-tools.js.
  const STYLE = `
    #xnow-settings-scrim {
      position: fixed;
      inset: 0;
      z-index: 2147483000;
      background: var(--xnow-scrim);
      opacity: 0;
      pointer-events: none;
      transition: opacity 160ms var(--xnow-ease);
    }
    #xnow-settings-scrim.is-open { opacity: 1; pointer-events: auto; }

    #xnow-settings, #xnow-settings * { box-sizing: border-box; }
    #xnow-settings {
      position: fixed;
      inset: 44px 16px 16px;
      margin: auto;
      max-width: 880px;
      max-height: 620px;
      z-index: 2147483001;
      display: grid;
      grid-template-columns: 232px minmax(0, 1fr);
      overflow: hidden;
      background: var(--xnow-bg);
      color: var(--xnow-text);
      border: 1px solid var(--xnow-border);
      border-radius: var(--xnow-radius-lg);
      box-shadow: var(--xnow-shadow);
      font: 14px/1.4 var(--xnow-font);
      opacity: 0;
      visibility: hidden;
      transform: translateY(8px);
      transition: transform 140ms var(--xnow-ease), opacity 140ms var(--xnow-ease), visibility 0s linear 140ms;
    }
    #xnow-settings.is-open {
      opacity: 1;
      visibility: visible;
      transform: none;
      transition: transform 200ms var(--xnow-ease), opacity 160ms var(--xnow-ease), visibility 0s;
    }
    #xnow-settings [hidden] { display: none; }
    :where(#xnow-settings) :is(p, h2, h3, dl, dd) { margin: 0; }
    :where(#xnow-settings) button { font: inherit; color: inherit; cursor: pointer; }
    :where(#xnow-settings) button:disabled { cursor: default; }

    .xnow-set-side {
      display: flex;
      flex-direction: column;
      min-height: 0;
      padding: 16px 12px;
      background: var(--xnow-raised);
      border-right: 1px solid var(--xnow-border);
    }
    .xnow-set-brand { display: flex; align-items: center; gap: 10px; padding: 0 8px 16px; }
    .xnow-set-brand img { width: 28px; height: 28px; border-radius: var(--xnow-radius-sm); }
    .xnow-set-title { font: 600 17px/1.2 var(--xnow-font-display); }
    .xnow-set-tabs { display: flex; flex-direction: column; gap: 2px; }
    .xnow-set-tab {
      display: flex;
      align-items: center;
      gap: 12px;
      height: 38px;
      padding: 0 10px;
      border: 0;
      border-radius: var(--xnow-radius-sm);
      background: transparent;
      text-align: left;
      white-space: nowrap;
      transition: background-color 120ms var(--xnow-ease);
    }
    .xnow-set-tab:hover { background: var(--xnow-hover); }
    .xnow-set-tab:active { background: var(--xnow-accent-soft); }
    .xnow-set-tab svg { width: 18px; height: 18px; flex: none; color: var(--xnow-sub); }
    .xnow-set-tab[aria-selected="true"] { background: var(--xnow-accent-soft); font-weight: 600; }
    .xnow-set-tab[aria-selected="true"] svg { color: var(--xnow-accent); }
    .xnow-set-value { margin-left: auto; font-size: 12.5px; font-weight: 400; color: var(--xnow-sub); font-variant-numeric: tabular-nums; }
    .xnow-set-status { margin-top: auto; padding: 16px 10px 0; font-size: 12.5px; color: var(--xnow-sub); }

    .xnow-set-main { position: relative; min-width: 0; min-height: 0; }
    .xnow-set-section { height: 100%; overflow-y: auto; padding: 24px 28px 28px; scrollbar-gutter: stable; }
    .xnow-set-section h3 { font: 600 22px/1.2 var(--xnow-font-display); }
    .xnow-set-lead { margin: 4px 48px 12px 0; color: var(--xnow-sub); }
    .xnow-set-close {
      position: absolute;
      top: 18px;
      right: 20px;
      z-index: 1;
      display: grid;
      place-items: center;
      width: 34px;
      height: 34px;
      padding: 0;
      border: 0;
      border-radius: var(--xnow-radius-sm);
      background: var(--xnow-bg);
      transition: background-color 120ms var(--xnow-ease);
    }
    .xnow-set-close:hover { background: var(--xnow-raised); }
    .xnow-set-close:active { background: var(--xnow-border); }
    .xnow-set-close svg { width: 18px; height: 18px; }

    .xnow-row { display: flex; align-items: center; gap: 24px; min-height: 64px; padding: 12px 0; }
    .xnow-row + .xnow-row, .xnow-saved-item + .xnow-saved-item { border-top: 1px solid var(--xnow-border); }
    .xnow-row-text { flex: 1; min-width: 0; }
    .xnow-row-label, .xnow-row-desc { display: block; }
    .xnow-row-label { font-size: 15px; }
    .xnow-row-desc { margin-top: 2px; font-size: 13px; color: var(--xnow-sub); text-wrap: pretty; }
    .xnow-ellipsis { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

    .xnow-switch {
      position: relative;
      flex: none;
      width: 44px;
      height: 24px;
      padding: 0;
      border: 0;
      border-radius: 12px;
      background: var(--xnow-track);
      transition: background-color 150ms var(--xnow-ease);
    }
    /* The target is taller than the drawn switch. */
    .xnow-switch::before { content: ""; position: absolute; inset: -8px; }
    .xnow-switch::after {
      content: "";
      position: absolute;
      top: 3px;
      left: 3px;
      width: 18px;
      height: 18px;
      border-radius: 50%;
      background: var(--xnow-knob);
      transition: transform 150ms var(--xnow-ease);
    }
    .xnow-switch[aria-checked="true"] { background: var(--xnow-accent); }
    .xnow-switch[aria-checked="true"]::after { transform: translateX(20px); }
    .xnow-switch:hover { filter: brightness(1.1); }
    .xnow-switch:active::after { transform: scale(0.9); }
    .xnow-switch[aria-checked="true"]:active::after { transform: translateX(20px) scale(0.9); }
    .xnow-switch:disabled { opacity: 0.5; }

    .xnow-seg {
      display: flex;
      flex: none;
      padding: 3px;
      gap: 2px;
      border-radius: var(--xnow-radius-md);
      background: var(--xnow-hover);
    }
    .xnow-seg button {
      height: 32px;
      padding: 0 14px;
      border: 0;
      border-radius: 9px;
      background: transparent;
      transition: background-color 120ms var(--xnow-ease);
    }
    .xnow-seg button:hover { background: var(--xnow-hover); }
    .xnow-seg button[aria-checked="true"] { background: var(--xnow-text); color: var(--xnow-bg); }

    .xnow-range { display: flex; align-items: center; gap: 12px; flex: none; }
    .xnow-range input {
      -webkit-appearance: none;
      appearance: none;
      width: 200px;
      height: 24px;
      margin: 0;
      background: linear-gradient(to right, var(--xnow-accent) var(--p, 0%), var(--xnow-track) var(--p, 0%)) center / 100% 4px no-repeat;
      border-radius: var(--xnow-radius-sm);
      cursor: pointer;
    }
    .xnow-range input::-webkit-slider-thumb {
      -webkit-appearance: none;
      width: 18px;
      height: 18px;
      border: 1px solid var(--xnow-border);
      border-radius: 50%;
      background: var(--xnow-knob);
      transition: transform 120ms var(--xnow-ease);
    }
    .xnow-range input:hover::-webkit-slider-thumb { transform: scale(1.12); }
    .xnow-range-value { min-width: 44px; text-align: right; font-variant-numeric: tabular-nums; }

    .xnow-times { display: flex; align-items: center; gap: 10px; flex: none; }
    .xnow-time {
      height: 36px;
      padding: 0 10px;
      border: 1px solid var(--xnow-track);
      border-radius: var(--xnow-radius-sm);
      background: transparent;
      color: inherit;
      font: inherit;
      font-variant-numeric: tabular-nums;
      color-scheme: dark;
    }
    html[data-xnow-theme="light"] .xnow-time { color-scheme: light; }

    .xnow-day { padding: 12px 0 4px; }
    .xnow-day-bar {
      position: relative;
      height: 44px;
      border-radius: var(--xnow-radius-sm);
      background:
        repeating-linear-gradient(to right, var(--xnow-border) 0 1px, transparent 1px calc(100% / 24)),
        var(--xnow-raised);
      overflow: hidden;
    }
    .xnow-day-quiet { position: absolute; top: 0; bottom: 0; background: var(--xnow-accent-fill); }
    .xnow-day-now { position: absolute; top: 0; bottom: 0; width: 2px; margin-left: -1px; background: var(--xnow-text); }
    .xnow-day-hours { display: flex; justify-content: space-between; margin-top: 6px; font-size: 12.5px; color: var(--xnow-sub); font-variant-numeric: tabular-nums; }
    .xnow-quiet-now { padding: 8px 0 12px; border-bottom: 1px solid var(--xnow-border); }

    .xnow-themes { display: flex; gap: 12px; flex: none; }
    .xnow-themes button {
      display: grid;
      gap: 6px;
      justify-items: center;
      padding: 4px 4px 6px;
      border: 2px solid transparent;
      border-radius: var(--xnow-radius-md);
      background: transparent;
      transition: background-color 120ms var(--xnow-ease);
    }
    .xnow-themes button:hover { background: var(--xnow-hover); }
    .xnow-themes button[aria-checked="true"] { border-color: var(--xnow-accent); }
    .xnow-theme-picture {
      display: grid;
      grid-template-columns: 14px 1fr 20px;
      gap: 5px;
      width: 112px;
      height: 64px;
      padding: 7px;
      border-radius: var(--xnow-radius-sm);
      border: 1px solid var(--xnow-border);
    }
    .xnow-theme-picture i { border-radius: 3px; }
    .xnow-theme-picture.is-light { background: var(--xnow-paper-light); }
    .xnow-theme-picture.is-light i { background: var(--xnow-paper-light-mark); }
    .xnow-theme-picture.is-dark { background: var(--xnow-paper-dark); }
    .xnow-theme-picture.is-dark i { background: var(--xnow-paper-dark-mark); }

    .xnow-pill {
      flex: none;
      height: 34px;
      padding: 0 12px;
      border: 1px solid var(--xnow-border);
      border-radius: var(--xnow-radius-sm);
      background: transparent;
      transition: background-color 120ms var(--xnow-ease);
    }
    .xnow-pill:hover { background: var(--xnow-hover); }
    .xnow-pill:active { background: var(--xnow-accent-soft); }
    .xnow-saved-item { display: flex; align-items: center; gap: 16px; min-height: 60px; padding: 10px 0; }
    .xnow-empty { padding: 20px 0; color: var(--xnow-sub); }

    #xnow-settings-about h3 { position: absolute; clip-path: inset(50%); }
    .xnow-about-mast { display: flex; align-items: center; gap: 20px; padding: 4px 48px 24px 0; }
    .xnow-about-mast img { width: 88px; height: 88px; border-radius: 20px; }
    .xnow-about-name { font: 700 32px/1.1 var(--xnow-font-display); letter-spacing: -0.02em; }
    .xnow-about-version { margin-top: 4px; color: var(--xnow-sub); font-variant-numeric: tabular-nums; }
    .xnow-about-line { margin-top: 8px; font-size: 15px; }
    .xnow-about-features { display: grid; grid-template-columns: 168px minmax(0, 1fr); border-top: 1px solid var(--xnow-border); }
    .xnow-about-features dt, .xnow-about-features dd { padding: 10px 0; border-bottom: 1px solid var(--xnow-border); }
    .xnow-about-features dt { padding-right: 16px; font-weight: 600; }
    .xnow-about-features dd { color: var(--xnow-sub); }
    .xnow-about-credit { padding-top: 20px; }
    .xnow-about-links { display: flex; gap: 20px; padding-top: 8px; }
    .xnow-link { color: var(--xnow-accent); text-decoration: none; border-radius: 4px; }
    .xnow-link:hover { text-decoration: underline; }
    .xnow-link:active { opacity: 0.7; }

    /* A narrow window, or a high zoom: the list becomes a strip on top. */
    @media (max-width: 760px) {
      #xnow-settings { grid-template-columns: minmax(0, 1fr); grid-template-rows: auto minmax(0, 1fr); max-height: none; }
      .xnow-set-side { padding: 10px 12px; border-right: 0; border-bottom: 1px solid var(--xnow-border); }
      .xnow-set-brand, .xnow-set-status, .xnow-set-value { display: none; }
      .xnow-set-tabs { flex-direction: row; overflow-x: auto; scrollbar-width: none; }
      .xnow-set-section { padding: 18px 18px 24px; }
      .xnow-row { flex-wrap: wrap; gap: 12px; }
      .xnow-row-text { flex-basis: 200px; }
      .xnow-about-features { grid-template-columns: minmax(0, 1fr); }
      .xnow-about-features dt { padding-bottom: 0; border-bottom: 0; }
      .xnow-about-features dd { padding-top: 2px; }
    }

    /* Focus layout: hides the trend and promo cards in the right column. X's cards
       are <aside> (promos) and <section> (trends) inside the sidebar column. The
       search box is neither, so it stays. */
    html[data-xnow-focus] [data-testid="sidebarColumn"] :is(section, aside) { display: none; }

    /* applyToPage resolves "System" to this attribute, so one rule is enough. */
    html[data-xnow-motion="reduce"] :is(#xnow-settings, #xnow-settings-scrim),
    html[data-xnow-motion="reduce"] #xnow-settings *,
    html[data-xnow-motion="reduce"] #xnow-settings *::after { transition: none; }
    @media (prefers-reduced-motion: reduce) {
      html:not([data-xnow-motion="full"]) :is(#xnow-settings, #xnow-settings-scrim) { transition: none; }
    }
  `;

  let scrim = null;
  let sheet = null;
  let status = null;
  const tabs = new Map();

  function statusLine(view) {
    return view.closeToTray ? "Closing hides to tray." : "Closing quits X-Now.";
  }

  function render() {
    if (!sheet) return;
    controls.forEach(node => node.sync?.());
    if (!state.view) return;
    status.textContent = `${statusLine(state.view)} Changes save as you make them.`;
    tabs.forEach(({ value, read }) => { if (read) value.textContent = read(state.view); });
  }

  function select(id) {
    state.section = tabs.has(id) ? id : "window";
    tabs.forEach(({ tab, panel }, key) => {
      const on = key === state.section;
      tab.setAttribute("aria-selected", String(on));
      tab.tabIndex = on ? 0 : -1;
      panel.hidden = !on;
    });
  }

  function build() {
    scrim = el("div");
    scrim.id = "xnow-settings-scrim";
    scrim.addEventListener("click", close);

    sheet = el("section", "xnow-ui");
    sheet.id = "xnow-settings";
    sheet.setAttribute("role", "dialog");
    sheet.setAttribute("aria-modal", "true");
    sheet.setAttribute("aria-labelledby", "xnow-settings-title");

    const side = el("div", "xnow-set-side");
    const brand = el("div", "xnow-set-brand");
    const mark = el("img");
    mark.src = BRAND_ICON;
    mark.alt = "";
    const title = el("h2", "xnow-set-title", "X-Now settings");
    title.id = "xnow-settings-title";
    brand.append(mark, title);
    status = el("p", "xnow-set-status");
    const list = el("div", "xnow-set-tabs");
    list.setAttribute("role", "tablist");
    list.setAttribute("aria-label", "Sections");
    side.append(brand, list, status);

    const main = el("div", "xnow-set-main");
    const closeButton = el("button", "xnow-set-close");
    closeButton.type = "button";
    closeButton.setAttribute("aria-label", "Close settings");
    closeButton.append(icon("close"));
    closeButton.addEventListener("click", close);

    SECTIONS.forEach(([id, name, glyph, lead, content, read]) => {
      const tab = el("button", "xnow-set-tab");
      tab.type = "button";
      tab.id = `xnow-settings-tab-${id}`;
      tab.setAttribute("role", "tab");
      tab.setAttribute("aria-controls", `xnow-settings-${id}`);
      const value = el("span", "xnow-set-value");
      tab.append(icon(glyph), name, value);
      tab.addEventListener("click", () => select(id));
      list.append(tab);

      const panel = el("div", "xnow-set-section");
      panel.id = `xnow-settings-${id}`;
      panel.setAttribute("role", "tabpanel");
      panel.setAttribute("aria-labelledby", tab.id);
      panel.append(el("h3", null, name));
      if (lead) panel.append(el("p", "xnow-set-lead", lead));
      panel.append(...content());
      main.append(panel);
      tabs.set(id, { tab, panel, value, read });
    });
    list.addEventListener("keydown", event => {
      const ids = Array.from(tabs.keys());
      const at = ids.indexOf(state.section);
      const next = {
        ArrowDown: at + 1, ArrowRight: at + 1, ArrowUp: at - 1, ArrowLeft: at - 1, Home: 0, End: ids.length - 1
      }[event.key];
      if (next === undefined) return;
      event.preventDefault();
      select(ids[(next + ids.length) % ids.length]);
      tabs.get(state.section).tab.focus();
    });

    main.append(closeButton);
    // The style travels with the window when X rebuilds its page.
    sheet.append(el("style", null, STYLE), side, main);
    select(state.section);
    document.body.append(scrim, sheet);
  }

  function open(section) {
    if (!sheet) build();
    else if (!sheet.isConnected) document.body.append(scrim, sheet);
    select(section || state.section);
    const { tab } = tabs.get(state.section);
    if (state.open) return tab.focus({ preventScroll: true });
    state.lastFocus = document.activeElement;
    state.open = true;
    scrim.classList.add("is-open");
    sheet.classList.add("is-open");
    window.dispatchEvent(new CustomEvent("xnow:settings-open", { detail: { open: true } }));
    render();
    loadSettings(0);
    state.releaseFocus = trapFocus(sheet);
    tab.focus({ preventScroll: true });
  }

  function close() {
    if (!state.open) return;
    state.open = false;
    state.releaseFocus();
    scrim.classList.remove("is-open");
    sheet.classList.remove("is-open");
    window.dispatchEvent(new CustomEvent("xnow:settings-open", { detail: { open: false } }));
    state.lastFocus?.focus?.({ preventScroll: true });
  }

  window.__xnowOpenSettings = open;
  window.__xnowCloseSettings = close;
  window.__xnowToggleSettings = () => (state.open ? close() : open());
  // Called by the native side when a tray change or another settings write lands.
  window.__xnowSettingsChanged = () => {
    writes = writes.then(() => loadSettings(0, writeSeq));
  };

  // Capture phase, so X's own shortcuts behind the window do not see the key.
  document.addEventListener("keydown", event => {
    if (!state.open || event.key !== "Escape") return;
    event.stopPropagation();
    close();
  }, true);

  // Same rule as x-rail.js: a failure here must not stop the other page scripts.
  function start() {
    try {
      build();
      loadSettings();
    } catch (error) {
      console.error("[X-Now] settings did not start:", error);
    }
  }
  if (document.body) start();
  else document.addEventListener("DOMContentLoaded", start, { once: true });
})();

