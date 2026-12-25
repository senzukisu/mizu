// Messaging with the browser process. Loaded by every Mizu surface and internal page.
//
//   mizu.send('new_tab')                       fire-and-forget command
//   await mizu.request('history_query', {...}) command with a reply
//   mizu.on('state', (msg) => …)               push events from the browser
'use strict';

const mizu = (() => {
  const webview = window.chrome && window.chrome.webview;
  let nextId = 1;
  const pending = new Map();
  const handlers = new Map();

  if (webview) {
    webview.addEventListener('message', (event) => {
      const msg = event.data;
      if (!msg || typeof msg !== 'object') return;
      if (msg.type === 'reply') {
        const p = pending.get(msg.rid);
        if (!p) return;
        pending.delete(msg.rid);
        if (msg.ok) p.resolve(msg.data === undefined ? null : msg.data);
        else p.reject(new Error(msg.error || 'Request failed'));
        return;
      }
      for (const fn of handlers.get(msg.type) || []) {
        try {
          fn(msg);
        } catch (e) {
          console.error('[mizu]', msg.type, e);
        }
      }
    });
  }

  return {
    available: !!webview,
    send(cmd, args = {}) {
      if (webview) webview.postMessage({ ...args, cmd });
    },
    request(cmd, args = {}) {
      if (!webview) return Promise.reject(new Error('Not running inside Mizu'));
      const rid = nextId++;
      return new Promise((resolve, reject) => {
        pending.set(rid, { resolve, reject });
        webview.postMessage({ ...args, rid, cmd });
        setTimeout(() => {
          if (pending.delete(rid)) reject(new Error('Timed out'));
        }, 120000);
      });
    },
    on(type, fn) {
      if (!handlers.has(type)) handlers.set(type, []);
      handlers.get(type).push(fn);
    },
  };
})();

// Small DOM helper used by all surfaces: never parses HTML, so data from web pages (titles,
// URLs) can never become markup.
function h(tag, props, ...children) {
  const el = document.createElement(tag);
  if (props) {
    for (const [k, v] of Object.entries(props)) {
      if (v === undefined || v === null || v === false) continue;
      if (k === 'class') el.className = v;
      else if (k === 'text') el.textContent = v;
      else if (k === 'style' && typeof v === 'object') Object.assign(el.style, v);
      else if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2), v);
      else if (k === 'dataset') Object.assign(el.dataset, v);
      else if (v === true) el.setAttribute(k, '');
      else el.setAttribute(k, String(v));
    }
  }
  for (const c of children.flat()) {
    if (c === null || c === undefined || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}

function formatBytes(n) {
  if (!(n >= 0)) return '';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024;
    i++;
  }
  return `${n < 10 && i > 0 ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
}

function formatDuration(sec) {
  if (!(sec >= 0)) return '';
  if (sec < 60) return `${Math.max(1, Math.round(sec))} s`;
  if (sec < 3600) return `${Math.round(sec / 60)} min`;
  return `${Math.floor(sec / 3600)} h ${Math.round((sec % 3600) / 60)} min`;
}

// File type badge for downloads: the extension on a colour that says what kind of file it is.
const FILE_KINDS = [
  ['doc', /^(pdf|docx?|odt|rtf|txt|md|xlsx?|ods|csv|pptx?|odp|epub)$/],
  ['arc', /^(zip|rar|7z|tar|gz|tgz|bz2|xz|zst|cab|iso)$/],
  ['img', /^(png|jpe?g|gif|webp|avif|bmp|svg|ico|heic|tiff?)$/],
  ['vid', /^(mp4|mkv|webm|mov|avi|wmv|m4v|flv)$/],
  ['aud', /^(mp3|flac|wav|ogg|opus|m4a|aac|wma)$/],
  ['app', /^(exe|msi|msix|appx|bat|cmd|ps1|apk|dmg|jar)$/],
  ['code', /^(js|ts|json|html?|css|py|rs|c|cpp|h|java|go|xml|ya?ml|toml|sh)$/],
];
function fileBadge(name) {
  const m = /\.([a-z0-9]{1,8})$/i.exec(name || '');
  const ext = m ? m[1].toLowerCase() : '';
  const kind = (FILE_KINDS.find(([, re]) => re.test(ext)) || ['other'])[0];
  return h('div', { class: `fbadge k-${kind}`, translate: 'no', title: ext ? ext.toUpperCase() : '' }, ext ? ext.slice(0, 4).toUpperCase() : icon('file'));
}

function hostOf(url) {
  try {
    return new URL(url).hostname.replace(/^www\./, '');
  } catch {
    return '';
  }
}

// ── Helpers for internal pages ──────────────────────────────
let toastTimer = 0;
// `action` ({ label, run }) adds a button, e.g. Undo.
function showToast(message, action) {
  const el = document.getElementById('toast');
  if (!el) return;
  const hide = () => el.classList.remove('show');
  el.replaceChildren(message);
  if (action) {
    el.append(h('button', { text: action.label, onclick: () => {
      hide();
      action.run();
    } }));
  }
  el.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(hide, action ? 6000 : 2800);
}

function pageHead(title, ...extra) {
  return h('header', { class: 'page-head' }, h('img', { src: '/_/logo.svg', alt: '' }), h('h1', { text: title }), h('div', { class: 'grow' }), ...extra);
}

function searchBox(placeholder, onInput) {
  const input = h('input', { type: 'search', placeholder });
  let t = 0;
  input.addEventListener('input', () => {
    clearTimeout(t);
    t = setTimeout(() => onInput(input.value), 160);
  });
  // "/" jumps to the search box, as on many sites.
  document.addEventListener('keydown', (e) => {
    if (e.key !== '/' || e.ctrlKey || e.altKey || e.target.closest?.('input, textarea, select, dialog')) return;
    e.preventDefault();
    input.focus();
  });
  return h('div', { class: 'search' }, icon('search'), input);
}

function switchInput(checked, onChange, opts = {}) {
  const el = h('input', { type: 'checkbox', class: 'switch', checked: !!checked, disabled: !!opts.disabled, 'aria-label': opts.label || '' });
  el.addEventListener('change', () => onChange(el.checked));
  return el;
}

function relativeTime(ms) {
  const d = new Date(ms);
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  if (sameDay) return d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  return d.toLocaleDateString([], { day: 'numeric', month: 'short', year: d.getFullYear() === now.getFullYear() ? undefined : 'numeric' });
}

// Enter in a dialog's field presses its main button.
document.addEventListener('keydown', (e) => {
  if (e.key !== 'Enter' || e.isComposing || e.defaultPrevented || !e.target.matches?.('dialog input:not([type=checkbox])')) return;
  const go = e.target.closest('dialog').querySelector('.btn.primary');
  if (!go || go.disabled) return;
  e.preventDefault();
  go.click();
});

// The site's own icon when Mizu has it, else its letter.
function siteIcon(url, title, data) {
  if (!data) return letterAvatar(url, title);
  const img = h('img', { src: data, alt: '', draggable: 'false' });
  const card = h('div', { class: 'fav img' }, img);
  // Sites give dark browsers a light icon: that one needs a dark card to be seen.
  img.addEventListener('load', () => card.classList.toggle('dark', isLight(img)), { once: true });
  return card;
}
function isLight(img) {
  const size = 16;
  const ctx = Object.assign(document.createElement('canvas'), { width: size, height: size }).getContext('2d', { willReadFrequently: true });
  ctx.drawImage(img, 0, 0, size, size);
  const px = ctx.getImageData(0, 0, size, size).data;
  let sum = 0;
  let seen = 0;
  for (let i = 0; i < px.length; i += 4) {
    const a = px[i + 3] / 255;
    sum += a * (0.299 * px[i] + 0.587 * px[i + 1] + 0.114 * px[i + 2]);
    seen += a;
  }
  return seen > 0 && sum / seen > 200;
}

// One suggestion, the same under the address bar and on the new tab page.
const SUG_ICONS = { suggest: 'search', navigate: 'globe', search: 'search', history: 'history', bookmark: 'star', internal: 'drop', tab: 'tabs', calc: 'sliders', command: 'sparkle', engine: 'search' };
function suggestionRow(s, selected) {
  const ours = s.kind === 'internal' || s.kind === 'command';
  const hint = s.kind === 'calc' ? `${s.display} · ${i18n.tr('Enter to copy')}` : s.display;
  return h('div', { class: `sug k-${s.kind}${selected ? ' sel' : ''}` },
    icon(s.icon || SUG_ICONS[s.kind] || 'globe'),
    h('span', { class: 't', text: s.title, translate: ours ? null : 'no' }),
    s.display && s.display !== s.title ? h('span', { class: 'd', text: hint, translate: s.kind === 'tab' || s.kind === 'search' ? null : 'no' }) : null,
    s.keys ? h('kbd', { text: s.keys, translate: 'no' }) : null);
}

/** The letter that stands for a site: "W" for en.wikipedia.org, not "E". */
function siteLetter(url, title) {
  const host = hostOf(url);
  const name = host.split('.').length > 2 ? host.replace(/^([a-z]{2}|m)\./, '') : host;
  return (name || title || '?').charAt(0).toUpperCase();
}
function letterAvatar(url, title) {
  const s = hostOf(url) || title || '?';
  let hash = 0;
  for (const c of s) hash = (hash * 31 + c.charCodeAt(0)) | 0;
  const hue = Math.abs(hash) % 360;
  return h('div', { class: 'fav', text: siteLetter(url, title), style: { background: `hsl(${hue} 55% 55% / 0.18)`, color: `hsl(${hue} 50% 45%)` } });
}
