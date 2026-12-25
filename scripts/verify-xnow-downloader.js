// jsdom checks for the Downloader window (frontend/downloader.html + downloader.js).
'use strict';

const fs = require('fs');
const path = require('path');
const { JSDOM } = require('jsdom');

const ROOT = path.join(__dirname, '..');
const HTML = fs.readFileSync(path.join(ROOT, 'frontend', 'downloader.html'), 'utf8');
const JS = fs.readFileSync(path.join(ROOT, 'frontend', 'downloader.js'), 'utf8');

let passed = 0;
let failed = 0;
function assert(cond, label) {
  if (cond) passed++;
  else { failed++; console.error(`  ✗ FAIL: ${label}`); }
}
const tick = (ms = 10) => new Promise(resolve => setTimeout(resolve, ms));

const format = (id, label, ext, width, height, approxBytes = null) => ({
  id, label, ext, width, height, approxBytes, bandwidth: 0, videoUrl: `https://pbs.twimg.com/media/${id}`
});
const POST = {
  tweetId: '1899999999999999999',
  username: 'eliza_huang',
  displayName: 'Eliza Huang',
  postUrl: 'https://x.com/eliza_huang/status/1899999999999999999',
  createdAt: '2026-11-20T10:30:00Z',
  text: 'Testing multi-media X post',
  ffmpegAvailable: true,
  selectedItem: 0,
  fileStem: 'eliza_huang-20261120-1899999999999999999',
  notice: null,
  items: [
    { index: 0, kind: 'video', thumbnailUrl: 'https://pbs.twimg.com/a.jpg', note: null,
      formats: [format('mp4-0', '720p', 'mp4', 1280, 720, 31457280), format('mp4-1', '360p', 'mp4', 640, 360, 5242880)] },
    { index: 1, kind: 'image', thumbnailUrl: 'https://pbs.twimg.com/b.png', note: null,
      formats: [format('img-orig', 'Original PNG', 'png', 1600, 900), format('img-jpg-large', 'Large JPG', 'jpg', 1600, 900)] }
  ]
};
const GIF = { ...POST, tweetId: '222333444', items: [
  { index: 0, kind: 'gif', thumbnailUrl: null, note: null, formats: [format('gif', 'Animated GIF', 'gif', 640, 360)] }
] };
const TEXT_ONLY = { ...POST, items: [], notice: 'This post has no photo, video or GIF.' };
const BROADCAST = { ...POST, items: [{ index: 0, kind: 'video', thumbnailUrl: null, formats: [], note: 'Live video cannot be saved.' }] };

const link = id => `https://x.com/eliza_huang/status/${id}`;

// Opens the window. `answers` replaces the native side's answer per command.
async function open({ context = null, clipboard = '', answers = {}, query = '' } = {}) {
  const dom = new JSDOM(HTML.replace(/<script src=.*?<\/script>/g, ''), {
    runScripts: 'dangerously', url: `http://tauri.localhost/downloader.html${query}`, pretendToBeVisual: true
  });
  const { window } = dom;
  const calls = [];
  const clip = { text: clipboard };
  let progress = () => {};
  Object.defineProperty(window.navigator, 'clipboard', { value: {
    readText: async () => clip.text, writeText: async text => { clip.text = text; }
  } });
  window.__TAURI__ = {
    core: { invoke: async (cmd, args) => {
      calls.push({ cmd, args });
      if (answers[cmd]) return answers[cmd](args);
      return {
        take_pending_downloader_context: () => context,
        inspect_x_post: () => POST,
        download_post_selection: () => args.mode === 'bundle'
          ? { savedPaths: ['1.mp4', '2.png'], textPath: 'post.txt', subfolder: POST.fileStem, warning: null }
          : { savedPaths: ['C:\\Downloads\\X-Now\\one.mp4'], textPath: null, subfolder: null, warning: null },
        save_post_text: () => 'C:\\Downloads\\X-Now\\post.txt',
        open_downloads_folder: () => undefined
      }[cmd]();
    } },
    event: { listen: async (_name, handler) => { progress = payload => handler({ payload }); return () => {}; } }
  };
  const atFirstPaint = () => window.document.documentElement.dataset.theme;
  window.eval(JS);
  const firstTheme = atFirstPaint();
  await tick(20);
  const $ = id => window.document.getElementById(id);
  return {
    window, $, calls, clip, firstTheme,
    progress: payload => progress(payload),
    last: cmd => calls.filter(call => call.cmd === cmd).at(-1),
    state: () => $('workbench').dataset.state,
    status: () => $('status-box').textContent,
    formats: () => Array.from($('format-list').querySelectorAll('[role=radio]')),
    thumbs: () => Array.from($('slide-strip').children),
    key: (target, key, extra = {}) => target.dispatchEvent(
      new window.KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...extra })),
    async go(url) { $('url-input').value = url; $('inspect-btn').click(); await tick(20); }
  };
}

// A promise that is settled by hand.
function deferred() {
  const handle = {};
  handle.promise = new Promise((resolve, reject) => Object.assign(handle, { resolve, reject }));
  return handle;
}

async function main() {
  // Opened from a post on X.
  let app = await open({
    query: '?theme=dim',
    context: { url: POST.postUrl, payloadJson: '{"seed":true}', itemHint: 'https://pbs.twimg.com/b.png', theme: 'dim' }
  });
  const { $ } = app;
  assert(app.firstTheme === 'dim', 'the theme is right before the first paint');
  const asked = app.last('inspect_x_post')?.args;
  assert(asked?.seedPayloadJson === '{"seed":true}' && asked?.itemHint === 'https://pbs.twimg.com/b.png',
    'an opened post is read by itself, with the seed and the clicked item');
  assert($('url-input').value === POST.postUrl && $('caption-input').value === POST.text, 'link and text are shown');
  assert(app.state() === 'ready' && app.status() === 'Found 2 items.', 'the ready state says what was found');
  assert($('post-name').textContent === 'Eliza Huang' && $('post-meta').textContent.startsWith('@eliza_huang, '),
    'the author and date are shown');
  assert($('engine-badge').textContent.includes('FFmpeg found'), 'FFmpeg state is shown');
  assert(app.thumbs().length === 2 && !$('film').hidden, 'every item has a thumbnail');
  assert(app.formats().map(button => button.textContent).join('|') === '720p1280 x 720about 30 MB|360p640 x 360about 5 MB',
    'each quality shows its size');
  assert($('download-selected-label').textContent === 'Download video, 720p', 'the best quality is chosen');
  assert($('output-name-preview').textContent === `${POST.fileStem}-item-1.mp4`, 'the file name is the native one');
  assert(!$('download-audio-btn').disabled, 'sound only works for a video');

  // Quality by keyboard, then the photo.
  app.formats()[0].focus();
  app.key(app.formats()[0], 'ArrowDown');
  assert(app.formats()[1].getAttribute('aria-checked') === 'true' && $('download-selected-label').textContent.endsWith('360p'),
    'arrow keys change the quality');
  assert(app.thumbs()[0].getAttribute('aria-pressed') === 'true', 'and do not change the item');
  app.window.document.activeElement.blur();
  app.key(app.window.document.body, 'ArrowRight');
  assert(app.thumbs()[1].getAttribute('aria-pressed') === 'true', 'the right arrow key shows the next item');
  assert($('output-name-preview').textContent.endsWith('-item-2.png'), 'the file name follows the item');
  assert($('download-audio-btn').disabled && !$('download-audio-btn').hidden, 'sound only is off for a photo');
  assert($('next-slide-btn').disabled && !$('prev-slide-btn').disabled, 'the last item has no next one');

  // Zoom.
  assert(!$('preview-zoom-bar').hidden, 'a photo can be zoomed');
  $('preview-zoom-slider').value = '200';
  $('preview-zoom-slider').dispatchEvent(new app.window.Event('input', { bubbles: true }));
  assert($('preview-zoom-label').textContent === '200%' && $('preview-thumb').style.transform.includes('scale(2)'),
    'the slider zooms the photo');
  app.key(app.window.document.body, '+');
  assert($('preview-zoom-label').textContent === '215%', 'plus zooms in');
  app.key(app.window.document.body, 'ArrowLeft');
  assert($('preview-thumb').style.transform.includes('translate(32px, 0px)')
    && app.thumbs()[1].getAttribute('aria-pressed') === 'true', 'arrows move a zoomed photo, not the item');
  app.key(app.window.document.body, '0');
  assert($('preview-zoom-label').textContent === '100%', 'zero fits the photo');
  $('preview-zoom-slider').focus();
  app.key($('preview-zoom-slider'), 'ArrowLeft');
  assert(app.thumbs()[1].getAttribute('aria-pressed') === 'true', 'arrows on the slider keep the item');
  app.thumbs()[0].click();
  assert($('preview-zoom-bar').hidden, 'a video has no zoom');

  // Theme.
  const light = app.window.document.querySelector('[data-theme-pick="light"]');
  light.click();
  assert(app.window.document.documentElement.dataset.theme === 'light' && light.getAttribute('aria-checked') === 'true',
    'the theme can be changed');
  light.focus();
  app.key(light, 'ArrowRight');
  assert(app.window.document.documentElement.dataset.theme === 'black', 'theme keys wrap around');

  // Saving.
  $('caption-input').value = 'Edited';
  $('download-selected-btn').click();
  await tick();
  const single = app.last('download_post_selection').args;
  assert(single.mode === 'single' && single.itemIndex === 0 && single.formatId === 'mp4-0' && single.customText === 'Edited',
    'Download saves the chosen file');
  assert(app.status().endsWith('one.mp4') && $('progress').hidden, 'and says where it is');
  $('download-audio-btn').click();
  await tick();
  assert(app.last('download_post_selection').args.mode === 'audio', 'Sound only saves the sound');
  $('download-bundle-btn').click();
  await tick();
  assert(app.last('download_post_selection').args.mode === 'bundle' && app.status().includes('2 files and post.txt'),
    'Save all saves the items and the text');
  $('save-caption-btn').click();
  await tick();
  assert(app.last('save_post_text').args.customText === 'Edited' && app.status().endsWith('post.txt'),
    'Save text saves the edited text');
  $('open-folder-btn').click();
  assert(app.last('open_downloads_folder'), 'Open folder opens the folder');
  $('copy-stem-btn').click();
  await tick();
  assert(app.clip.text.endsWith('-item-1.mp4') && $('copy-stem-btn').textContent === 'Copied', 'the file name can be copied');
  $('copy-caption-btn').click();
  await tick();
  assert(app.clip.text === 'Edited', 'the text can be copied');
  app.key(app.window.document.body, 'l', { ctrlKey: true });
  assert(app.window.document.activeElement === $('url-input'), 'Ctrl+L goes to the link');

  // Clear forgets the old post, so it cannot be saved by mistake.
  $('clear-url-btn').click();
  assert(app.state() === 'empty' && $('download-selected-btn').disabled && !$('preview-thumb') && $('film').hidden, 'Clear empties the window');

  // Other kinds of post.
  app = await open({ answers: { inspect_x_post: ({ url }) => url.includes('/1') ? GIF : url.includes('/2') ? TEXT_ONLY : BROADCAST } });
  assert(app.state() === 'empty', 'without a link the window waits');
  await app.go(link('1'));
  assert(app.$('download-audio-btn').hidden && app.$('film').hidden, 'a GIF has no sound and one item needs no strip');
  assert(app.$('download-selected-label').textContent === 'Download GIF, Animated GIF', 'a GIF is named as one');
  await app.go(link('2'));
  assert(app.state() === 'nomedia' && app.status() === 'Found the text of this post.' && app.$('download-selected-btn').hidden
    && !app.$('save-caption-btn').disabled, 'a post without media still offers its text');
  await app.go(link('3'));
  assert(app.$('format-list').textContent === 'Live video cannot be saved.' && app.$('download-selected-btn').disabled,
    'an item without a file says why');

  // Errors, and trying again.
  let fail = true;
  app = await open({ answers: { inspect_x_post: () => { if (fail) throw 'X does not show this post.'; return POST; } } });
  await app.go(link('4'));
  assert(app.state() === 'failed' && app.$('preview-empty-text').textContent === 'X does not show this post.'
    && !app.$('retry-btn').hidden && app.$('progress').hidden, 'a failure shows its reason');
  fail = false;
  app.$('retry-btn').click();
  await tick();
  assert(app.state() === 'ready' && app.$('retry-btn').hidden, 'Try again reads the post again');

  // A second link while the first is still being read: the newest wins.
  const slow = deferred();
  app = await open({ answers: { inspect_x_post: ({ url }) => url.includes('/5') ? slow.promise : GIF } });
  await app.go(link('5'));
  assert(app.state() === 'reading' && !app.$('progress').hidden, 'reading is shown');
  await app.go(link('6'));
  slow.resolve(POST);
  await tick();
  assert(app.$('download-selected-label').textContent.includes('GIF'), 'a late answer does not replace a newer post');

  // Progress, and a link that arrives during a download.
  const saving = deferred();
  app = await open({ context: { url: POST.postUrl }, answers: { download_post_selection: () => saving.promise } });
  app.$('download-selected-btn').click();
  app.progress({ received: 15728640, size: 31457280 });
  assert(app.status() === 'Downloading, 15 MB of 30 MB.' && app.$('progress').style.getPropertyValue('--done') === '0.5',
    'a download shows how far it is');
  app.progress({ completed: 1, total: 2 });
  assert(app.status() === 'Saved 1 of 2 items.', 'saving a whole post counts its items');
  const before = app.calls.filter(call => call.cmd === 'inspect_x_post').length;
  await app.go(link('7'));
  assert(app.calls.filter(call => call.cmd === 'inspect_x_post').length === before, 'a link waits for the download');
  saving.resolve({ savedPaths: ['one.mp4'], textPath: null, subfolder: null, warning: 'Saved 360p instead.' });
  await tick(20);
  assert(app.last('inspect_x_post').args.url === link('7'), 'and is read after it');

  // The clipboard.
  app = await open({ clipboard: `look: ${link('8')}?s=20` });
  assert(app.last('inspect_x_post')?.args.url.includes(link('8')), 'a copied link is read when the window opens');
  app = await open({ clipboard: 'some private text' });
  assert(!app.last('inspect_x_post') && app.$('url-input').value === '', 'other copied text is left alone');
  app.clip.text = link('9');
  app.window.dispatchEvent(new app.window.Event('focus'));
  await tick();
  assert(app.last('inspect_x_post')?.args.url === link('9'), 'a link copied later is read when the window gets the focus');

  console.log(`\n${passed} passed, ${failed} failed`);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch(err => {
  console.error(err);
  process.exit(1);
});
