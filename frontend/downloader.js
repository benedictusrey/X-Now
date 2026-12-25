// Copyright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// X-Now — High-performance desktop client for X (https://github.com/benedictusrey/X-Now)
// Licensed under the MIT License.

// The Downloader window. The native side finds the post, its files and their names
// (downloader.rs); this shows them and sends back what the user picked.
(() => {
  const $ = id => document.getElementById(id);
  const root = document.documentElement;
  const workbench = $("workbench");
  const urlInput = $("url-input");
  const previewBox = $("preview-box");
  const strip = $("slide-strip");
  const formatList = $("format-list");
  const captionInput = $("caption-input");
  const progress = $("progress");
  const themeButtons = Array.from(document.querySelectorAll("[data-theme-pick]"));

  let post = null;
  let itemIndex = 0;
  let formatId = null;
  let downloading = false;
  let inspectRun = 0;   // the latest inspection wins; an older answer is dropped
  let queued = null;    // a link that arrived during a download
  let retry = null;
  let thumb = null;
  let zoom = 1;
  let panX = 0;
  let panY = 0;
  let lastClipboardLink = "";

  function invoke(command, args = {}) {
    const call = window.__TAURI__?.core?.invoke;
    return typeof call === "function"
      ? call(command, args)
      : Promise.reject(new Error("X-Now native bridge is unavailable."));
  }
  const messageOf = error => String(error?.message || error);

  // ── Theme ────────────────────────────────────────────────────────────────
  function applyTheme(theme) {
    root.dataset.theme = theme === "dim" || theme === "light" ? theme : "black";
    themeButtons.forEach(button => {
      const on = button.dataset.themePick === root.dataset.theme;
      button.setAttribute("aria-checked", String(on));
      button.tabIndex = on ? 0 : -1;
    });
  }
  applyTheme(new URLSearchParams(location.search).get("theme"));

  // Arrow keys, Home and End move the choice, as in every native radio group.
  function radioKeys(group, pick) {
    group.addEventListener("keydown", event => {
      const buttons = Array.from(group.querySelectorAll("[role=radio]"));
      const at = buttons.indexOf(document.activeElement);
      const next = {
        ArrowRight: at + 1, ArrowDown: at + 1, ArrowLeft: at - 1, ArrowUp: at - 1, Home: 0, End: buttons.length - 1
      }[event.key];
      if (next === undefined || at < 0) return;
      event.preventDefault();
      const button = buttons[(next + buttons.length) % buttons.length];
      button.focus();
      pick(button);
    });
    group.addEventListener("click", event => {
      const button = event.target.closest("[role=radio]");
      if (button && !button.disabled) pick(button);
    });
  }
  radioKeys(themeButtons[0].parentElement, button => applyTheme(button.dataset.themePick));
  radioKeys(formatList, button => selectFormat(button.dataset.format));

  // ── Status and progress ──────────────────────────────────────────────────
  function setStatus(text, tone = "") {
    $("status-box").textContent = text;
    $("status-box").dataset.tone = tone;
  }

  // `done` runs from 0 to 1; without it, the bar only shows that work goes on.
  function setProgress(on, done) {
    progress.hidden = !on;
    progress.toggleAttribute("data-unknown", done === undefined);
    progress.style.setProperty("--done", String(done ?? 0));
    $("status-footer").dataset.busy = on ? "1" : "0";
  }

  function sizeText(bytes) {
    if (!bytes) return "";
    const mb = bytes / 1048576;
    return mb >= 1000 ? `${(mb / 1024).toFixed(1)} GB` : `${mb >= 10 ? Math.round(mb) : Number(Math.max(mb, 0.1).toFixed(1))} MB`;
  }

  // ── Link field ───────────────────────────────────────────────────────────
  // Only decides whether to start by itself. The native side reads the link.
  const LINK = /(?:^|[\s(<"'/.])(?:(?:x|twitter|fxtwitter|vxtwitter|fixupx|fixvx|xcancel)\.com|nitter\.net)\/\S*?(?:status(?:es)?|article)\/\d+/i;
  const isLink = text => LINK.test(text);
  const shortcut = key => `${/mac/i.test(navigator.platform) ? "Cmd" : "Ctrl"}+${key}`;

  function syncLinkField() {
    const text = urlInput.value.trim();
    $("clear-url-btn").hidden = !text;
    $("url-hint").textContent = !text
      ? `Starts by itself when you paste a link. ${shortcut("L")} jumps here.`
      : isLink(text) || /^\d{5,24}$/.test(text) ? "" : "A post link looks like x.com/name/status/123.";
  }

  // ── Post ─────────────────────────────────────────────────────────────────
  const EMPTY = {
    empty: ["Paste a link to a post", "Or right-click a photo or video on X and choose Open in X-Now Downloader."],
    reading: ["Reading the post", "X-Now asks X for every photo, video and size."]
  };

  function setState(name, title, text) {
    workbench.dataset.state = name;
    const [heading, line] = title ? [title, text] : EMPTY[name] || ["", ""];
    $("preview-empty-title").textContent = heading;
    $("preview-empty-text").textContent = line;
    $("retry-btn").hidden = name !== "failed";
  }

  function showPost(next) {
    post = next;
    clearThumb();
    if (!post) {
      $("film").hidden = true;
      return syncActions();
    }
    const known = post.username ? `@${post.username}` : "X post";
    $("post-name").textContent = post.displayName || known;
    const date = new Date(post.createdAt);
    $("post-meta").textContent = [
      post.displayName ? known : "",
      Number.isNaN(date.getTime()) ? "" : date.toLocaleDateString(undefined, { dateStyle: "medium" })
    ].filter(Boolean).join(", ");
    captionInput.value = post.text || "";
    $("engine-badge").hidden = false;
    $("engine-badge").textContent = post.ffmpegAvailable
      ? "FFmpeg found. Sound only and GIF are ready."
      : "Install FFmpeg for sound only and GIF.";
    buildStrip();
    const hasMedia = post.items.length > 0;
    for (const id of ["format-field", "name-field", "download-selected-btn"]) $(id).hidden = !hasMedia;
    if (hasMedia) {
      setState("ready");
      selectItem(Math.min(post.selectedItem || 0, post.items.length - 1));
    } else {
      setState("nomedia", "No media in this post", "You can still copy or save its text.");
    }
    syncActions();
  }

  async function inspect(raw, context = {}) {
    const url = String(raw || "").trim();
    if (!url) {
      setStatus("Paste a link to an X post first.", "warn");
      urlInput.focus();
      return;
    }
    if (downloading) {
      queued = { ...context, url };
      return;
    }
    urlInput.value = url;
    syncLinkField();
    const run = ++inspectRun;
    showPost(null);
    setState("reading");
    setStatus("Reading the post.");
    setProgress(true);
    try {
      const found = await invoke("inspect_x_post", {
        url,
        seedPayloadJson: context.payloadJson || null,
        itemHint: context.itemHint || null
      });
      if (run !== inspectRun) return;
      showPost(found);
      const count = found.items.length;
      if (!count) setStatus("Found the text of this post.", "ok"); // the preview says there is no media
      else setStatus(found.notice || (count === 1 ? "Found 1 item." : `Found ${count} items.`), found.notice ? "warn" : "ok");
    } catch (error) {
      if (run !== inspectRun) return;
      retry = () => inspect(url, context);
      setState("failed", "Nothing to show", messageOf(error));
      setStatus("The post could not be read.", "err");
    }
    setProgress(false);
  }

  // ── Items ────────────────────────────────────────────────────────────────
  const item = () => post?.items?.[itemIndex] || null;
  const format = () => item()?.formats.find(entry => entry.id === formatId) || null;
  const KIND = { video: "Video", gif: "GIF", image: "Photo" };

  function picture(url, alt) {
    const image = document.createElement("img");
    image.alt = alt;
    image.referrerPolicy = "no-referrer";
    image.draggable = false;
    image.src = url;
    return image;
  }

  function buildStrip() {
    $("film").hidden = post.items.length < 2;
    strip.replaceChildren(...post.items.map((entry, index) => {
      const button = document.createElement("button");
      button.type = "button";
      button.title = `${KIND[entry.kind]} ${index + 1}`;
      button.setAttribute("aria-label", `${KIND[entry.kind]} ${index + 1} of ${post.items.length}`);
      if (entry.thumbnailUrl) button.append(picture(entry.thumbnailUrl, ""));
      const label = document.createElement("span");
      label.textContent = entry.kind === "image" ? String(index + 1) : `${index + 1} ${KIND[entry.kind]}`;
      button.append(label);
      button.addEventListener("click", () => selectItem(index));
      return button;
    }));
  }

  function selectItem(index) {
    itemIndex = index;
    Array.from(strip.children).forEach((button, at) => {
      button.setAttribute("aria-pressed", String(at === index));
      if (at === index) button.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    });
    formatList.replaceChildren(...item().formats.map(entry => {
      const button = document.createElement("button");
      button.type = "button";
      button.dataset.format = entry.id;
      button.setAttribute("role", "radio");
      const name = document.createElement("b");
      name.textContent = entry.label;
      const size = document.createElement("span");
      size.textContent = entry.width && entry.height ? `${entry.width} x ${entry.height}` : "";
      const weight = document.createElement("span");
      weight.textContent = entry.approxBytes ? `about ${sizeText(entry.approxBytes)}` : entry.ext.toUpperCase();
      button.append(name, size, weight);
      return button;
    }));
    if (!item().formats.length) {
      const note = document.createElement("p");
      note.textContent = item().note || "X offers no file for this item.";
      formatList.append(note);
    }
    selectFormat(item().formats[0]?.id ?? null);
    showThumb();
    syncActions();
  }

  function selectFormat(id) {
    formatId = id;
    formatList.querySelectorAll("[role=radio]").forEach(button => {
      const on = button.dataset.format === id;
      button.setAttribute("aria-checked", String(on));
      button.tabIndex = on ? 0 : -1;
    });
    const count = post.items.length;
    const ext = format()?.ext || "";
    const number = String(itemIndex + 1).padStart(count >= 10 ? 2 : 1, "0");
    $("output-name-preview").textContent = ext ? `${post.fileStem}${count > 1 ? `-item-${number}` : ""}.${ext}` : "";
    $("preview-tag").textContent = `${count > 1 ? `${itemIndex + 1} of ${count}, ` : ""}${KIND[item().kind]}`;
    $("download-selected-label").textContent = format()
      ? `Download ${KIND[item().kind].toLowerCase().replace("gif", "GIF")}, ${format().label}`
      : "Download";
  }

  function syncActions() {
    const items = post?.items || [];
    const hasVideo = items.some(entry => entry.kind === "video");
    const audio = $("download-audio-btn");
    $("download-selected-btn").disabled = downloading || !format();
    audio.hidden = !hasVideo;
    audio.disabled = downloading || !post?.ffmpegAvailable || item()?.kind !== "video" || !format();
    audio.title = !post?.ffmpegAvailable
      ? "Needs FFmpeg"
      : item()?.kind === "video" ? "Saves the sound as an .m4a file" : "Choose a video first";
    $("download-bundle-btn").hidden = !items.length;
    $("download-bundle-btn").disabled = downloading;
    $("download-bundle-label").textContent = items.length > 1 ? `Save all ${items.length} and the text` : "Save with the text";
    $("save-caption-btn").disabled = downloading;
    $("copy-caption-btn").disabled = !captionInput.value.trim();
    $("caption-count").textContent = `${captionInput.value.length.toLocaleString()} characters`;
    $("prev-slide-btn").disabled = itemIndex <= 0;
    $("next-slide-btn").disabled = itemIndex >= items.length - 1;
  }

  function stepItem(step) {
    const next = itemIndex + step;
    if (post?.items[next]) selectItem(next);
  }

  // ── Preview ──────────────────────────────────────────────────────────────
  function clearThumb() {
    thumb?.remove();
    thumb = null;
    $("preview-empty").hidden = false;
    $("preview-tag").hidden = true;
    $("preview-zoom-bar").hidden = true;
    setZoom(1);
  }

  // X's largest quick picture first, then the plain thumbnail.
  function showThumb() {
    clearThumb();
    const shown = item();
    const large = shown.kind === "image" ? shown.formats.find(entry => entry.id.endsWith("jpg-large"))?.videoUrl : null;
    const urls = [large, shown.thumbnailUrl].filter(Boolean);
    $("preview-empty-title").textContent = urls.length ? "" : "No preview";
    $("preview-empty-text").textContent = urls.length ? "" : "The file can still be saved.";
    $("preview-tag").hidden = false;
    if (!urls.length) return;
    thumb = picture(urls.shift(), `Preview of ${KIND[shown.kind].toLowerCase()} ${itemIndex + 1}`);
    thumb.id = "preview-thumb";
    $("preview-empty").hidden = true;
    $("preview-zoom-bar").hidden = shown.kind !== "image";
    const image = thumb;
    image.addEventListener("error", () => {
      if (urls.length) image.src = urls.shift();
      else if (image === thumb) {
        clearThumb();
        $("preview-tag").hidden = false;
        $("preview-empty-title").textContent = "No preview";
        $("preview-empty-text").textContent = "The file can still be saved.";
      }
    });
    previewBox.prepend(image);
  }

  const canZoom = () => Boolean(thumb) && item()?.kind === "image";

  function setZoom(next) {
    zoom = Math.max(1, Math.min(4, Math.round(next * 100) / 100));
    if (zoom === 1) panX = panY = 0;
    drawZoom();
  }

  function drawZoom() {
    if (thumb) thumb.style.transform = zoom > 1 ? `translate(${panX}px, ${panY}px) scale(${zoom})` : "";
    const percent = Math.round(zoom * 100);
    $("preview-zoom-slider").value = String(percent);
    $("preview-zoom-label").textContent = `${percent}%`;
    $("preview-zoom-reset-btn").disabled = zoom === 1;
    previewBox.classList.toggle("is-zoomable", zoom > 1);
  }

  $("preview-zoom-slider").addEventListener("input", event => setZoom(Number(event.target.value) / 100));
  $("preview-zoom-out-btn").addEventListener("click", () => setZoom(zoom - 0.15));
  $("preview-zoom-in-btn").addEventListener("click", () => setZoom(zoom + 0.15));
  $("preview-zoom-reset-btn").addEventListener("click", () => setZoom(1));
  previewBox.addEventListener("wheel", event => {
    if (!canZoom()) return;
    event.preventDefault();
    setZoom(zoom + (event.deltaY < 0 ? 0.15 : -0.15));
  }, { passive: false });
  previewBox.addEventListener("dblclick", event => {
    if (canZoom() && !event.target.closest(".preview-zoom-bar")) setZoom(zoom > 1 ? 1 : 2);
  });

  let pan = null;
  const endPan = () => {
    pan = null;
    previewBox.classList.remove("is-panning");
  };
  previewBox.addEventListener("pointerdown", event => {
    if (event.button !== 0 || zoom === 1 || event.target.closest(".preview-zoom-bar")) return;
    pan = { x: event.clientX - panX, y: event.clientY - panY };
    previewBox.classList.add("is-panning");
    previewBox.setPointerCapture?.(event.pointerId);
  });
  previewBox.addEventListener("pointermove", event => {
    if (!pan) return;
    panX = event.clientX - pan.x;
    panY = event.clientY - pan.y;
    drawZoom();
  });
  for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) previewBox.addEventListener(type, endPan);
  window.addEventListener("blur", endPan);

  // ── Saving ───────────────────────────────────────────────────────────────
  async function download(mode) {
    if (downloading || !post) return;
    downloading = true;
    syncActions();
    setProgress(true);
    setStatus({ audio: "Saving the sound.", bundle: `Saving ${post.items.length} items.` }[mode] || `Downloading ${format().label}.`);
    try {
      const result = await invoke("download_post_selection", {
        post, itemIndex, formatId, mode, customText: captionInput.value
      });
      const saved = result.subfolder
        ? `Saved ${result.savedPaths.length} ${result.savedPaths.length === 1 ? "file" : "files"}${result.textPath ? " and post.txt" : ""} to Downloads/X-Now/${result.subfolder}`
        : `Saved ${result.savedPaths[0]}`;
      setStatus(result.warning ? `${saved}\n${result.warning}` : saved, result.warning ? "warn" : "ok");
    } catch (error) {
      setStatus(messageOf(error), "err");
    }
    await finishSaving();
  }

  async function saveText() {
    if (downloading || !post) return;
    downloading = true;
    syncActions();
    try {
      setStatus(`Saved ${await invoke("save_post_text", { post, customText: captionInput.value })}`, "ok");
    } catch (error) {
      setStatus(messageOf(error), "err");
    }
    await finishSaving();
  }

  async function finishSaving() {
    downloading = false;
    setProgress(false);
    syncActions();
    const next = queued;
    queued = null;
    if (next) await inspect(next.url, next);
  }

  window.__TAURI__?.event?.listen("downloader-progress", ({ payload }) => {
    if (!downloading) return;
    if (payload.total) {
      setProgress(true, payload.completed / payload.total);
      setStatus(`Saved ${payload.completed} of ${payload.total} items.`);
    } else {
      setProgress(true, payload.size ? payload.received / payload.size : undefined);
      setStatus(`Downloading, ${sizeText(payload.received) || "0 MB"}${payload.size ? ` of ${sizeText(payload.size)}` : ""}.`);
    }
  }).catch(() => {});

  // ── Input ────────────────────────────────────────────────────────────────
  async function clipboardText() {
    try {
      return String(await navigator.clipboard.readText()).trim();
    } catch {
      return ""; // reading needs a focused window, and may be refused
    }
  }

  // A post link that was just copied loads by itself while nothing else is shown.
  async function inspectClipboard() {
    if (post || downloading || workbench.dataset.state !== "empty" || urlInput.value.trim()) return;
    const text = await clipboardText();
    if (text === lastClipboardLink || !isLink(text)) return;
    lastClipboardLink = text;
    await inspect(text);
  }

  async function loadContext() {
    const context = await invoke("take_pending_downloader_context").catch(() => null);
    if (context?.theme) applyTheme(context.theme);
    if (context?.url) await inspect(context.url, context);
    else await inspectClipboard();
  }

  $("paste-btn").addEventListener("click", async () => {
    const text = await clipboardText();
    if (text) return inspect(text);
    urlInput.focus();
    setStatus(`Press ${shortcut("V")} to paste the link.`);
  });
  $("clear-url-btn").addEventListener("click", () => {
    inspectRun += 1;
    urlInput.value = "";
    syncLinkField();
    if (!downloading) {
      showPost(null);
      setState("empty");
      setProgress(false);
      setStatus("Files are saved to Downloads/X-Now.");
    }
    urlInput.focus();
  });
  urlInput.addEventListener("input", syncLinkField);
  urlInput.addEventListener("paste", () => setTimeout(() => {
    if (isLink(urlInput.value)) inspect(urlInput.value);
  }));
  urlInput.addEventListener("keydown", event => {
    if (event.key === "Enter") inspect(urlInput.value);
  });
  $("inspect-btn").addEventListener("click", () => inspect(urlInput.value));
  $("retry-btn").addEventListener("click", () => retry?.());
  $("prev-slide-btn").addEventListener("click", () => stepItem(-1));
  $("next-slide-btn").addEventListener("click", () => stepItem(1));
  $("download-selected-btn").addEventListener("click", () => download("single"));
  $("download-audio-btn").addEventListener("click", () => download("audio"));
  $("download-bundle-btn").addEventListener("click", () => download("bundle"));
  $("save-caption-btn").addEventListener("click", saveText);
  $("open-folder-btn").addEventListener("click", () => {
    invoke("open_downloads_folder").catch(error => setStatus(messageOf(error), "err"));
  });
  captionInput.addEventListener("input", syncActions);

  function copyButton(id, text) {
    $(id).addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(text());
        $(id).textContent = "Copied";
        setTimeout(() => { $(id).textContent = "Copy"; }, 1200);
      } catch {
        setStatus("The clipboard is not available.", "warn");
      }
    });
  }
  copyButton("copy-stem-btn", () => $("output-name-preview").textContent);
  copyButton("copy-caption-btn", () => captionInput.value);

  window.addEventListener("keydown", event => {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "l") {
      event.preventDefault();
      urlInput.focus();
      urlInput.select();
      return;
    }
    const at = document.activeElement;
    if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
    if (at?.matches("textarea, input:not([type=range])")) return;
    const arrow = { ArrowLeft: [1, 0], ArrowRight: [-1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[event.key];
    if (canZoom() && "+=".includes(event.key)) setZoom(zoom + 0.15);
    else if (canZoom() && "-_".includes(event.key)) setZoom(zoom - 0.15);
    else if (canZoom() && ["0", "f", "F"].includes(event.key)) setZoom(1);
    else if (!arrow || at?.type === "range") return;
    else if (canZoom() && zoom > 1) {
      panX += arrow[0] * 32;
      panY += arrow[1] * 32;
      drawZoom();
    } else if (arrow[0]) stepItem(-arrow[0]);
    else return;
    event.preventDefault();
  });

  window.__xnowLoadDownloaderContext = loadContext;
  window.addEventListener("focus", inspectClipboard);
  syncLinkField();
  setState("empty");
  setStatus("Files are saved to Downloads/X-Now.");
  loadContext();
})();
