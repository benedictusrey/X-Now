// Copyright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// X-Now — High-performance desktop client for X (https://github.com/benedictusrey/X-Now)
// Licensed under the MIT License.

// Runs in the Downloader's hidden window only. X's page asks X for the post it
// shows; this keeps a copy of those answers for the native side, which reads
// them (`look_up_post` in lib.rs). It sends nothing itself.
(function () {
  if (window.top !== window) return;
  const answers = [];
  const isPost = url => /\/graphql\/[^/]+\/Tweet(?:ResultByRestId|ResultsByRestIds|Detail)\b/.test(String(url));

  const pageFetch = window.fetch;
  window.fetch = function (input) {
    const request = pageFetch.apply(this, arguments);
    if (isPost(input?.url || input)) {
      request.then(response => response.clone().text()).then(text => answers.push(text), () => {});
    }
    return request;
  };

  const open = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url) {
    if (isPost(url)) {
      this.addEventListener("load", () => {
        answers.push(typeof this.response === "string" ? this.response : JSON.stringify(this.response));
      });
    }
    return open.apply(this, arguments);
  };

  // Nobody sees this page, so nothing on it may play.
  HTMLMediaElement.prototype.play = () => Promise.reject(new DOMException("Hidden page", "NotAllowedError"));

  window.__xnowProbe = () => answers.splice(0);
})();
