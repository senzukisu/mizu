// "Block an element": runs once in the page after the user asks for it. The pointer outlines
// what is under it, a click opens a small panel (wider, narrower, block). Built with DOM calls
// and a constructed stylesheet, so it also works on sites with a strict security policy.
(() => {
  const TOKEN = __MIZU_TOKEN__;
  const T = __MIZU_TEXT__;
  const wv = window.chrome && window.chrome.webview;
  if (!wv || window.top !== window || document.querySelector('mizu-picker')) return;
  const post = wv.postMessage.bind(wv);
  const host = document.createElement('mizu-picker');
  const root = host.attachShadow({ mode: 'closed' });
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`
    :host { all: initial; position: fixed; inset: 0; z-index: 2147483647; pointer-events: none; font: 13px/1.45 "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif; }
    .box { position: fixed; border: 2px solid #2f9fb3; background: rgb(47 159 179 / .22); border-radius: 6px; box-shadow: 0 0 0 9999px rgb(8 18 26 / .28); transition: all .08s ease-out; }
    .panel { position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%); box-sizing: border-box; width: min(460px, calc(100vw - 32px)); padding: 16px; border-radius: 16px; background: #14212b; color: #e9f2f5; box-shadow: 0 12px 40px rgb(0 0 0 / .45); pointer-events: auto; }
    b { font-size: 14px; font-weight: 600; }
    p { margin: 4px 0 0; color: #a9bcc6; }
    code { display: block; margin: 12px 0; padding: 8px 10px; border-radius: 8px; background: #0c161d; color: #8fd6e2; font: 12px/1.4 Consolas, monospace; max-height: 54px; overflow: auto; overflow-wrap: anywhere; }
    .row { display: flex; flex-wrap: wrap; gap: 8px; }
    .grow { flex: 1; }
    button { all: unset; box-sizing: border-box; padding: 7px 14px; border-radius: 9px; background: #21333f; color: #e9f2f5; cursor: pointer; font: 600 13px/1.4 "Segoe UI", system-ui, sans-serif; }
    button:hover { background: #2b414f; }
    button:focus-visible { outline: 2px solid #8fd6e2; }
    button.go { background: #2f9fb3; color: #06141a; }
    button.go:hover { background: #45b4c8; }
    button[disabled] { opacity: .4; cursor: default; }`);
  root.adoptedStyleSheets = [sheet];

  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text) e.textContent = text;
    return e;
  };
  const box = el('div', 'box');
  const panel = el('div', 'panel');
  root.append(box, panel);

  // Generated names (css-1x2y3z, item-48213) change with every visit: not worth a rule.
  const stable = (n) => n.length < 40 && !/\d{3,}|^[a-z]{1,3}-?[\da-z]*\d[\da-z]*$/i.test(n);
  const count = (s) => {
    try {
      return document.querySelectorAll(s).length;
    } catch {
      return 0;
    }
  };
  const own = (e) => {
    const tag = CSS.escape(e.localName);
    if (e.id && stable(e.id)) return `#${CSS.escape(e.id)}`;
    const cls = [...e.classList].filter(stable).slice(0, 3).map((c) => `.${CSS.escape(c)}`).join('');
    return cls ? tag + cls : tag;
  };
  // The shortest path that names only this element (or its look-alikes by class).
  const selectorFor = (e) => {
    let s = own(e);
    if (s !== e.localName && count(s) <= 12) return s;
    const nth = (x) => {
      const same = x.parentElement ? [...x.parentElement.children].filter((y) => y.localName === x.localName) : [];
      return own(x) + (same.length > 1 ? `:nth-of-type(${same.indexOf(x) + 1})` : '');
    };
    s = nth(e);
    for (let p = e.parentElement, i = 0; p && p !== document.documentElement && i < 6 && count(s) !== 1; p = p.parentElement, i++) {
      s = `${p.id && stable(p.id) ? own(p) : nth(p)} > ${s}`;
    }
    return s;
  };

  let target = null;
  let chosen = false;
  const path = [];
  const outline = () => {
    if (!target) return;
    const r = target.getBoundingClientRect();
    Object.assign(box.style, { left: `${r.left - 2}px`, top: `${r.top - 2}px`, width: `${r.width}px`, height: `${r.height}px` });
  };
  const button = (text, fn, cls) => {
    const b = el('button', cls, text);
    b.type = 'button';
    b.addEventListener('click', fn);
    return b;
  };
  const allowed = (e) => e && e !== document.body && e !== document.documentElement && e !== host;

  const stop = () => {
    for (const [n, f] of events) window.removeEventListener(n, f, true);
    host.remove();
  };
  const block = () => {
    const selector = selectorFor(target);
    for (const e of document.querySelectorAll(selector)) e.style.setProperty('display', 'none', 'important');
    post({ mizu_pick: { token: TOKEN, selector } });
    stop();
  };
  const draw = () => {
    if (!chosen) {
      const row = el('div', 'row');
      row.append(el('span', 'grow'), button(T.cancel, stop));
      panel.replaceChildren(el('b', '', T.title), el('p', '', T.hint), row);
      return;
    }
    const s = selectorFor(target);
    const n = count(s);
    const wide = button(T.wider, () => {
      path.push(target);
      target = target.parentElement;
      draw();
    });
    wide.toggleAttribute('disabled', !allowed(target.parentElement));
    const narrow = button(T.narrower, () => {
      target = path.pop();
      draw();
    });
    narrow.toggleAttribute('disabled', !path.length);
    const row = el('div', 'row');
    const go = button(T.block, block, 'go');
    row.append(wide, narrow, el('span', 'grow'), button(T.cancel, stop), go);
    panel.replaceChildren(el('b', '', T.chosen), el('p', '', T.count.replace('{n}', n)), el('code', '', s), row);
    outline();
    go.focus();
  };

  const inside = (e) => e.composedPath().includes(host);
  const swallow = (e) => {
    if (inside(e)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  const events = [
    ['mousemove', (e) => {
      if (chosen || inside(e)) return;
      const t = document.elementFromPoint(e.clientX, e.clientY);
      if (allowed(t)) {
        target = t;
        outline();
      }
    }],
    ['click', (e) => {
      if (inside(e)) return;
      swallow(e);
      const t = document.elementFromPoint(e.clientX, e.clientY);
      if (!allowed(t)) return;
      target = t;
      path.length = 0;
      chosen = true;
      draw();
    }],
    ['mousedown', swallow],
    ['mouseup', swallow],
    ['pointerdown', swallow],
    ['pointerup', swallow],
    ['keydown', (e) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopImmediatePropagation();
      stop();
    }],
    ['scroll', outline],
    ['resize', outline],
  ];
  for (const [n, f] of events) window.addEventListener(n, f, true);
  (document.body || document.documentElement).append(host);
  draw();
})();
