// Copyright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// X-Now — High-performance desktop client for X (https://github.com/benedictusrey/X-Now)
// Licensed under the MIT License.

// The window buttons of the borderless window, on x.com and in the Downloader.
// The native side decides everything (`window_control` in lib.rs); this draws
// three buttons and turns the top edge of the page into a title bar.
(function () {
  if (window.top !== window || window.__xnowSetFrame) return;
  const BAR = 32;
  // The outermost pixels stay free, so the window can be resized from its top edge.
  const EDGE = 4;
  const INTERACTIVE = "a, button, input, textarea, select, summary, label, video, img, [contenteditable], "
    + "[role=button], [role=link], [role=tab], [role=menuitem], [role=slider], [role=radio], [role=switch]";
  const ICONS = {
    minimize: "M1 6h10",
    maximize: "M1.5 1.5h9v9h-9z",
    restore: "M3.5 3.5v-2h7v7h-2M1.5 3.5h7v7h-7z",
    close: "M1.5 1.5l9 9M10.5 1.5l-9 9"
  };

  const control = action => {
    const invoke = window.__TAURI__?.core?.invoke;
    return invoke ? invoke("window_control", { action }) : Promise.reject(new Error("no native bridge"));
  };
  const act = action => control(action).then(showMaximized, error => console.warn("X-Now window control:", error));

  let bar = null;
  let maximize = null;

  function icon(name) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 12 12");
    svg.setAttribute("aria-hidden", "true");
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", ICONS[name]);
    svg.appendChild(path);
    return svg;
  }

  function button(name, label, action) {
    const node = document.createElement("button");
    node.type = "button";
    node.className = `xnow-frame-${name}`;
    node.setAttribute("aria-label", label);
    node.title = label;
    node.appendChild(icon(name));
    node.addEventListener("click", () => act(action));
    return node;
  }

  function showMaximized(on) {
    if (!maximize || maximize.dataset.on === String(on)) return;
    maximize.dataset.on = String(on);
    const label = on ? "Restore window" : "Maximize window";
    maximize.setAttribute("aria-label", label);
    maximize.title = label;
    maximize.replaceChildren(icon(on ? "restore" : "maximize"));
  }

  let framed = false;
  function setFrame(borderless) {
    framed = borderless;
    document.documentElement.toggleAttribute("data-xnow-borderless", borderless);
  }
  window.__xnowSetFrame = setFrame;

  function build() {
    const style = document.createElement("style");
    style.textContent = `
      .xnow-frame { display: none; }
      html[data-xnow-borderless] .xnow-frame {
        position: fixed;
        top: 0;
        right: 0;
        z-index: 2147483647;
        display: flex;
        height: ${BAR}px;
        border-bottom-left-radius: 10px;
        overflow: hidden;
        background: var(--xnow-bg);
        color: var(--xnow-text);
      }
      html[data-xnow-borderless]:fullscreen .xnow-frame,
      html[data-xnow-borderless]:has(:fullscreen) .xnow-frame { display: none; }
      .xnow-frame button {
        display: grid;
        place-items: center;
        width: 44px;
        height: ${BAR}px;
        margin: 0;
        padding: 0;
        border: 0;
        border-radius: 0;
        background: transparent;
        color: inherit;
        cursor: default;
      }
      .xnow-frame svg {
        width: 12px;
        height: 12px;
        fill: none;
        stroke: currentColor;
        stroke-width: 1.1;
      }
      .xnow-frame button:hover { background: var(--xnow-hover); }
      .xnow-frame button:active { opacity: 0.7; }
      .xnow-frame button:focus-visible { outline: 2px solid var(--xnow-accent); outline-offset: -3px; }
      .xnow-frame .xnow-frame-close:hover { background: var(--xnow-close); color: var(--xnow-accent-ink); }
      /* X's search box and header buttons reach the window's top right corner
         when the page is narrower than about 1530 pixels. */
      html[data-xnow-borderless] [data-testid="sidebarColumn"] form[role="search"] {
        margin-right: clamp(0px, calc(140px - (100vw - 1265px) / 2), 140px);
      }
    `;
    bar = document.createElement("div");
    bar.className = "xnow-frame xnow-ui";
    bar.setAttribute("role", "group");
    bar.setAttribute("aria-label", "Window");
    maximize = button("maximize", "Maximize window", "toggle_maximize");
    bar.append(style, button("minimize", "Minimize", "minimize"), maximize, button("close", "Close", "close"));
    act("is_maximized");
    window.__TAURI__?.core?.invoke("get_settings").then(s => setFrame(s.borderless !== false), () => {});
  }

  // X rebuilds its whole page while it starts: nodes it does not know go, and <html>
  // loses its attributes. Without these buttons the window could not be closed.
  const guard = new MutationObserver(mount);
  function mount() {
    const root = document.documentElement;
    if (!root) return;
    if (!bar) build();
    if (bar.parentNode === root) return;
    root.append(bar);
    guard.observe(root, { childList: true });
    setFrame(framed);
    window.dispatchEvent(new CustomEvent("xnow:page-rebuilt"));
  }

  // Dragging starts only from the empty part of the top edge, so X's own tabs
  // and buttons there keep working.
  window.addEventListener("mousedown", event => {
    if (event.button !== 0 || event.clientY > BAR || event.clientY < EDGE) return;
    if (!document.documentElement.hasAttribute("data-xnow-borderless") || document.fullscreenElement) return;
    if (event.clientX >= document.documentElement.clientWidth) return; // the scrollbar
    if (!(event.target instanceof Element) || event.target.closest(INTERACTIVE)) return;
    event.preventDefault();
    act(event.detail === 2 ? "toggle_maximize" : "drag");
  }, true);

  let settle = 0;
  window.addEventListener("resize", () => {
    clearTimeout(settle);
    settle = setTimeout(() => act("is_maximized"), 120);
  }, { passive: true });

  guard.observe(document, { childList: true });
  mount();
})();
