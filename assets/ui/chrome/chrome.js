// Browser chrome: tab strip, toolbar, omnibox and bookmarks bar.
'use strict';

const $ = (id) => document.getElementById(id);
const els = {
  app: $('app'),
  tabs: $('tabs'),
  address: $('address'),
  omnibox: $('omnibox'),
  site: $('site'),
  star: $('star'),
  shield: $('shield-btn'),
  shieldCount: $('shield-count'),
  progress: $('progress'),
  downloads: $('downloads'),
  ring: document.querySelector('#dl-ring circle'),
  bookmarks: $('bookmarks'),
  toolbar: $('toolbar'),
  toast: $('toast'),
};

// The same document renders two surfaces: the top chrome and, for vertical tabs, the
// sidebar (loaded as mizu://chrome/?sidebar).
const SIDEBAR = new URLSearchParams(location.search).has('sidebar');
const VERTICAL = SIDEBAR;
let sideLayout = false; // top chrome: tabs are shown in the sidebar instead

let state = null;
let settings = null;
const favicons = new Map();
const tabEls = new Map();

if (SIDEBAR) {
  document.body.classList.add('sidebar-surface');
  const newTab = h('button', { class: 'vt-new', title: 'New tab (Ctrl+T)' }, h('span', { class: 'vt-plus' }, icon('plus')), h('span', { class: 'vt-label', text: 'New tab' }));
  newTab.addEventListener('click', () => mizu.send('new_tab'));
  const collapse = h('button', { class: 'vt-collapse', title: 'Collapse sidebar' }, icon('chevron-right'));
  collapse.addEventListener('click', () => mizu.send('sidebar_toggle'));
  // Tabs and the "New tab" button scroll together, so the button always sits under the last tab.
  els.pinZone = h('div', { class: 'vt-pin-zone', hidden: true }, icon('pin'), h('span', { text: 'Drop here to pin' }));
  const list = h('div', { id: 'vt-list' }, els.pinZone, els.tabs, newTab);
  list.addEventListener('dblclick', (e) => {
    if (e.target === list || e.target === els.tabs) mizu.send('new_tab');
  });
  // Drag the right edge to resize; double-click resets the width.
  const grip = h('div', { class: 'vt-grip', title: 'Drag to resize' });
  grip.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || document.body.classList.contains('collapsed')) return;
    e.preventDefault();
    grip.setPointerCapture(e.pointerId);
    grip.classList.add('active');
    // Screen coordinates stay valid while the view itself changes size.
    const startX = e.screenX;
    const startW = window.innerWidth;
    let pending = 0;
    let last = startW;
    const move = (ev) => {
      last = Math.max(160, Math.min(520, startW + (ev.screenX - startX) / (window.devicePixelRatio || 1) * (window.devicePixelRatio || 1)));
      if (pending) return;
      pending = requestAnimationFrame(() => {
        pending = 0;
        mizu.send('sidebar_resize', { width: last, commit: false });
      });
    };
    const up = () => {
      grip.removeEventListener('pointermove', move);
      grip.removeEventListener('pointerup', up);
      grip.removeEventListener('pointercancel', up);
      grip.classList.remove('active');
      mizu.send('sidebar_resize', { width: last, commit: true });
    };
    grip.addEventListener('pointermove', move);
    grip.addEventListener('pointerup', up);
    grip.addEventListener('pointercancel', up);
  });
  grip.addEventListener('dblclick', () => mizu.send('sidebar_resize', { width: 252, commit: true }));
  const count = h('span', { class: 'vt-count' });
  els.spaces = h('div', { class: 'vt-spaces' });
  // The top-chrome parts stay in the DOM (listeners below expect them) but are hidden by CSS.
  els.app.append(h('div', { id: 'vt' }, list, h('div', { class: 'vt-foot' }, h('div', { class: 'vt-foot-row' }, count, collapse), els.spaces)), grip);
}

els.space = h('div', { id: 'space', hidden: true });
// (In the sidebar the tab list has moved into the sidebar, which has its own switcher.)
if (!SIDEBAR) document.getElementById('tabstrip').insertBefore(els.space, els.tabs);

// ── Static buttons ───────────────────────────────────────────
$('new-tab').append(icon('plus'));
$('back').append(icon('back'));
$('forward').append(icon('forward'));
$('reload').append(icon('reload'));
$('home').append(icon('home'));
els.star.append(icon('star'));
els.shield.prepend(icon('shield'));
els.downloads.append(icon('download'));
$('menu').append(icon('menu'));
$('cap-min').append(icon('minimize'));
$('cap-max').append(icon('maximize'));
$('cap-close').append(icon('close'));

const rect = (el) => {
  const r = el.getBoundingClientRect();
  return { x: r.left, y: r.top, width: r.width, height: r.height };
};
const flyout = (kind, el, extra = {}) => mizu.send('show_flyout', { kind, anchor: rect(el), ...extra });

$('new-tab').addEventListener('click', () => mizu.send('new_tab'));
$('back').addEventListener('click', () => mizu.send('back'));
$('forward').addEventListener('click', () => mizu.send('forward'));
$('reload').addEventListener('click', (e) => {
  if (state?.nav?.loading) mizu.send('stop');
  else mizu.send('reload', { bypass_cache: e.shiftKey || e.ctrlKey });
});
$('home').addEventListener('click', () => mizu.send('home'));
$('menu').addEventListener('click', () => flyout('menu', $('menu')));
els.downloads.addEventListener('click', () => flyout('downloads', els.downloads));
const mediaBtn = document.getElementById('media-btn');
if (mediaBtn) {
  mediaBtn.prepend(icon('music'));
  mediaBtn.addEventListener('click', () => flyout('media', mediaBtn));
}
els.shield.addEventListener('click', () => flyout('shield', els.shield));
els.site.addEventListener('click', () => flyout('site_info', els.site));
const pwBtn = $('pw-btn');
pwBtn.append(icon('key'));
pwBtn.addEventListener('click', () => flyout('logins', pwBtn));
const extInstall = $('ext-install');
extInstall.append(icon('puzzle'), h('span', { text: 'Add to Mizu' }));
extInstall.addEventListener('click', () => {
  extInstall.disabled = true;
  toast('Installing extension…');
  mizu
    .request('extension_install_from_store', { url: state?.nav?.url || '' })
    .then((r) => toast(`${r.name} added to Mizu`))
    .catch((e) => toast(e.message))
    .finally(() => (extInstall.disabled = false));
});
els.star.addEventListener('click', () => {
  if (!state?.nav?.bookmarked) mizu.send('toggle_bookmark');
  flyout('bookmark', els.star);
});
$('cap-min').addEventListener('click', () => mizu.send('window', { action: 'minimize' }));
$('cap-max').addEventListener('click', () => mizu.send('window', { action: 'maximize' }));
$('cap-close').addEventListener('click', () => mizu.send('window', { action: 'close' }));
document.querySelector('.drag-fill').addEventListener('dblclick', () => mizu.send('new_tab'));
els.tabs.addEventListener('dblclick', (e) => {
  if (e.target === els.tabs) mizu.send('new_tab');
});

// ── Metrics: tell the browser how tall the chrome is and where the omnibox sits ──
let lastMetrics = '';
function reportMetrics() {
  if (SIDEBAR) return;
  const m = { height: Math.ceil(els.app.getBoundingClientRect().height), omnibox: rect(els.omnibox) };
  const key = JSON.stringify(m);
  if (key !== lastMetrics) {
    lastMetrics = key;
    mizu.send('chrome_metrics', m);
  }
}
new ResizeObserver(reportMetrics).observe(els.app);
new ResizeObserver(reportMetrics).observe(els.omnibox);

// ── Toasts ──────────────────────────────────────────────────
let chromeToastTimer = 0;
function toast(message) {
  els.toast.textContent = message;
  els.toast.classList.add('show');
  clearTimeout(chromeToastTimer);
  chromeToastTimer = setTimeout(() => els.toast.classList.remove('show'), 2600);
}

// ── Tabs ────────────────────────────────────────────────────
function favNode(t) {
  if (t.loading) return h('div', { class: 'spinner' });
  if (t.crashed) return icon('warning');
  if (t.internal) return icon('drop');
  const data = favicons.get(t.id);
  if (data) return h('img', { src: data, alt: '' });
  return t.url.startsWith('http') ? h('div', { class: 'letter', text: siteLetter(t.url, t.title) }) : icon('globe');
}

// Tabs are built once and then updated in place. Rebuilding children on every update
// (titles, favicons, loading) would replace the close button between mouse-down and
// mouse-up and lose clicks.
function buildTab(t) {
  const el = h('div', { class: 'tab', role: 'tab', dataset: { id: t.id } });
  const fav = h('div', { class: 'fav' });
  const title = h('div', { class: 'title' });
  const audio = h('button', { class: 'audio' });
  const close = h('button', { class: 'close', title: 'Close tab (Ctrl+W)' }, icon('close'));
  // Tree tabs (sidebar): the arrow folds or unfolds the tabs opened from this one.
  const twisty = h('button', { class: 'twisty', title: 'Fold or unfold' }, icon('chevron-down'));
  twisty.addEventListener('click', (e) => {
    e.stopPropagation();
    mizu.send('tab_tree_toggle', { id: Number(el.dataset.id) });
  });
  el.append(twisty, fav, title, audio, close);
  el._parts = { fav, title, audio, close, twisty, favKey: '', audioKey: '' };

  for (const b of [audio, close, twisty]) b.addEventListener('pointerdown', (e) => e.stopPropagation());
  audio.addEventListener('click', (e) => {
    e.stopPropagation();
    mizu.send('mute_tab', { id: Number(el.dataset.id), muted: !el._muted });
  });
  close.addEventListener('click', (e) => {
    e.stopPropagation();
    closeTab(el);
  });
  el.addEventListener('pointerdown', (e) => onTabPointerDown(e, el));
  // Experimental: double-click closes the tab.
  el.addEventListener('dblclick', (e) => {
    if (!settings?.labs?.double_click_closes_tab || e.target.closest('button')) return;
    e.preventDefault();
    closeTab(el);
  });
  el.addEventListener('auxclick', (e) => {
    if (e.button === 1) {
      e.preventDefault();
      closeTab(el);
    }
  });
  el.addEventListener('mousedown', (e) => {
    if (e.button === 1) e.preventDefault();
  });
  el.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    mizu.send('show_flyout', {
      kind: 'tab_menu',
      anchor: { x: e.clientX, y: e.clientY, width: 1, height: 1 },
      tab_id: Number(el.dataset.id),
    });
  });
  observeTab(el);
  return el;
}

function fillTab(el, t) {
  const p = el._parts;
  const favKey = [t.loading, t.crashed, t.internal, favicons.get(t.id) || '', hostOf(t.url)].join('|');
  if (p.favKey !== favKey) {
    p.favKey = favKey;
    p.fav.replaceChildren(favNode(t));
  }
  const text = t.title || 'New Tab';
  if (t.internal || !t.title) p.title.removeAttribute('translate');
  else p.title.setAttribute('translate', 'no');
  if (p.title.textContent !== text) p.title.textContent = text;
  const tip = t.title + (t.url && !t.internal ? `\n${t.url}` : '');
  if (el.title !== tip) el.title = tip;
  el._muted = !!t.muted;
  let audioKey = t.audible || t.muted ? (t.muted ? 'mute' : 'volume') : '';
  // Sites flip "playing" on and off (ads, buffering): keep the icon a moment so the tab
  // title doesn't jump back and forth.
  clearTimeout(p.audioHold);
  if (!audioKey && p.audioKey === 'volume') {
    audioKey = 'volume';
    p.audioHold = setTimeout(() => {
      p.audioKey = '';
      p.audio.classList.remove('on');
    }, 3000);
  }
  if (p.audioKey !== audioKey) {
    p.audioKey = audioKey;
    p.audio.classList.toggle('on', !!audioKey);
    if (audioKey) {
      p.audio.replaceChildren(icon(audioKey));
      p.audio.title = t.muted ? 'Unmute tab' : 'Mute tab';
    }
  }
}

// ── Tab animations (FLIP) ───────────────────────────────────
function motionMs(base) {
  if (document.documentElement.dataset.motion === 'off') return 0;
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return 0;
  return base;
}
const EASE_OUT = 'cubic-bezier(0.2, 0.8, 0.2, 1)';

// Records tab positions, runs `mutate`, then animates every tab from its old position.
function flip(mutate) {
  const dur = motionMs(220);
  const before = new Map();
  const pos = (el) => {
    const r = el.getBoundingClientRect();
    return [r.left, r.top];
  };
  if (dur) for (const el of els.tabs.children) if (!el._out) before.set(el, pos(el));
  const follower = VERTICAL && document.querySelector('#vt-list > .vt-new');
  if (dur && follower) before.set(follower, pos(follower));
  mutate();
  if (!dur) return;
  for (const [el, old] of before) {
    if (!el.isConnected || el._out) continue;
    const now = pos(el);
    const dx = old[0] - now[0];
    const dy = old[1] - now[1];
    if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) continue;
    el.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }], { duration: dur, easing: EASE_OUT });
  }
}

// Takes a tab out of the layout immediately and fades it out where it stood.
function ghostOut(el) {
  if (el._out) return;
  el._out = true;
  const strip = els.tabs.getBoundingClientRect();
  const r = el.getBoundingClientRect();
  el.classList.add('ghost');
  el.classList.remove('active');
  Object.assign(el.style, {
    left: `${r.left - strip.left + (VERTICAL ? 0 : els.tabs.scrollLeft)}px`,
    top: VERTICAL ? `${r.top - strip.top + els.tabs.scrollTop}px` : '',
    bottom: VERTICAL ? 'auto' : '',
    width: `${r.width}px`,
    height: `${r.height}px`,
  });
  const dur = motionMs(160);
  if (!dur) return el.remove();
  el.animate(
    [{ opacity: 1, transform: 'scale(1)' }, { opacity: 0, transform: VERTICAL ? 'translateX(-12px) scale(0.96)' : 'scale(0.92) translateY(2px)' }],
    { duration: dur, easing: 'ease-in', fill: 'forwards' },
  ).onfinish = () => el.remove();
  // The animation's finish can arrive late while the window is busy: never let a closed tab
  // linger on screen.
  setTimeout(() => el.remove(), dur + 60);
}

function animateIn(el) {
  const dur = motionMs(240);
  if (!dur) return;
  el.animate(
    [{ opacity: 0, transform: VERTICAL ? 'translateX(-14px)' : 'translateY(8px) scale(0.94)' }, { opacity: 1, transform: 'none' }],
    { duration: dur, easing: 'cubic-bezier(0.34, 1.25, 0.5, 1)' },
  );
}

function closeTab(el) {
  const id = Number(el.dataset.id);
  tabEls.delete(id);
  flip(() => ghostOut(el));
  mizu.send('close_tab', { id });
}

let lastOrder = '';
let lastGroupSig = '';

// The chip that names a group: click to collapse or expand, right-click for its menu (name,
// colour, ungroup, close). Quick repeated clicks only toggle.
function groupChip(g) {
  const count = (state.tabs || []).filter((t) => t.group === g.id).length;
  const chip = h('div', { class: `gchip g-${g.color}${g.collapsed ? ' collapsed' : ''}`, title: g.name || i18n.tr('Tab group'), role: 'button', dataset: { group: String(g.id) } },
    h('span', { class: 'gchip-dot' }),
    g.name ? h('span', { class: 'gchip-name', text: g.name }) : null,
    g.collapsed ? h('span', { class: 'gchip-count', text: String(count) }) : null);
  chip.addEventListener('click', () => mizu.send('group_update', { id: g.id, collapsed: !g.collapsed }));
  const menu = (e) => {
    e.preventDefault();
    const r = chip.getBoundingClientRect();
    mizu.send('show_flyout', { kind: 'group_menu', anchor: { x: r.left, y: r.bottom, width: r.width, height: 1 }, tab_id: g.id });
  };
  chip.addEventListener('contextmenu', menu);
  return chip;
}

// Spaces: the strip shows the current space's tabs only.
const spaceTabs = () => (state?.tabs || []).filter((t) => (t.space ?? 0) === (state.active_space ?? 0));
const spaceName = (s) => s.name || (s.id === 0 ? i18n.tr('Main') : i18n.tr(`Space ${s.id + 1}`));

// The switcher: a button per space (sidebar footer) or one button for the current space
// (top strip, only once there is more than one). Right-click opens the space menu.
function spaceButton(s, active) {
  const b = h('button', { class: `space-btn g-${s.color}${active ? ' on' : ''}`, title: spaceName(s), dataset: { space: String(s.id) } }, icon(s.icon || 'home'));
  b.addEventListener('click', () => (active ? flyout('space_menu', b) : mizu.send('space_switch', { id: s.id })));
  b.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    if (!active) mizu.send('space_switch', { id: s.id });
    flyout('space_menu', b);
  });
  return b;
}
let lastSpaceSig = '';
function renderSpaces() {
  const spaces = state.spaces || [];
  const sig = JSON.stringify(spaces) + (state.active_space ?? 0) + (SIDEBAR ? 's' : sideLayout ? 'h' : 't');
  if (sig === lastSpaceSig) return;
  lastSpaceSig = sig;
  if (SIDEBAR) {
    const add = h('button', { class: 'space-btn space-add', title: 'New space' }, icon('plus'));
    add.addEventListener('click', () => mizu.send('space_create', {}));
    els.spaces.replaceChildren(...spaces.map((s) => spaceButton(s, s.id === (state.active_space ?? 0))), add);
    // One space: nothing to switch between (Menu → New space adds one).
    els.spaces.hidden = spaces.length < 2;
    return;
  }
  const cur = spaces.find((s) => s.id === (state.active_space ?? 0));
  const show = !sideLayout && spaces.length > 1 && cur;
  els.space.hidden = !show;
  if (show) {
    const b = spaceButton(cur, true);
    b.append(h('span', { class: 'space-name', text: spaceName(cur) }));
    els.space.replaceChildren(b);
  }
}

function renderTabs() {
  renderSpaces();
  const tabs = spaceTabs();
  const order = tabs.map((t) => t.id).join(',');
  const structural = order !== lastOrder;
  lastOrder = order;

  const update = () => {
    const seen = new Set();
    const fresh = [];
    for (const t of tabs) {
      seen.add(t.id);
      let el = tabEls.get(t.id);
      if (!el) {
        el = buildTab(t);
        tabEls.set(t.id, el);
        if (rendered) fresh.push(el);
      }
      el.classList.toggle('active', t.id === state.active);
      el.classList.toggle('pinned', !!t.pinned);
      el.classList.toggle('away', !!t.away);
      el.classList.toggle('sleeping', !!t.sleeping);
      el.setAttribute('aria-selected', t.id === state.active ? 'true' : 'false');
      fillTab(el, t);
    }
    for (const [id, el] of tabEls) {
      if (!seen.has(id)) {
        tabEls.delete(id);
        ghostOut(el);
      }
    }
    // Tab groups: a chip before each group's first tab; tabs carry the group's colour and
    // hide while the group is collapsed (the active tab always shows).
    const groups = new Map((state.groups || []).map((g) => [g.id, g]));
    for (const t of tabs) {
      const el = tabEls.get(t.id);
      const g = t.group != null ? groups.get(t.group) : null;
      el.dataset.group = g ? String(g.id) : '';
      el.classList.toggle('grouped', !!g);
      for (const c of [...el.classList]) if (c.startsWith('g-')) el.classList.remove(c);
      if (g) el.classList.add(`g-${g.color}`);
      el.classList.toggle('g-hidden', !!(g && g.collapsed && t.id !== state.active));
      el.classList.toggle('in-split', Array.isArray(state.split) && state.split.includes(t.id));
      if (VERTICAL) {
        el.style.setProperty('--depth', String(t.depth || 0));
        el.classList.toggle('tree-kid', (t.depth || 0) > 0);
        el.classList.toggle('tree-parent', (t.kids || 0) > 0);
        el.classList.toggle('tree-folded', !!t.tree_collapsed);
        el.classList.toggle('tree-hidden', !!t.tree_hidden && t.id !== state.active);
        el._parts.twisty.title = t.tree_collapsed ? i18n.tr(t.kids === 1 ? 'Show 1 tab' : `Show ${t.kids} tabs`) : i18n.tr('Fold');
      }
    }
    const sig = JSON.stringify(state.groups || []) + order + tabs.map((t) => t.group).join(',');
    if (structural || sig !== lastGroupSig) {
      lastGroupSig = sig;
      for (const chip of els.tabs.querySelectorAll('.gchip')) chip.remove();
      // One linear pass: append live tabs in order (ghosts are absolutely positioned).
      let prev = null;
      for (const t of tabs) {
        const el = tabEls.get(t.id);
        if (t.group != null && t.group !== prev && groups.has(t.group)) els.tabs.append(groupChip(groups.get(t.group)));
        prev = t.group;
        els.tabs.append(el);
      }
    }
    return fresh;
  };

  if (structural && rendered) {
    let fresh = [];
    flip(() => (fresh = update()));
    fresh.forEach(animateIn);
  } else {
    update();
  }
  rendered = true;
  if (VERTICAL) els.tabs.classList.toggle('has-tree', tabs.some((t) => (t.kids || 0) > 0));
  if (!VERTICAL) {
    updateStripOverflow();
    const active = state.active;
    if (active !== lastActiveTab) {
      lastActiveTab = active;
      requestAnimationFrame(revealActiveTab);
    }
  }
}
let rendered = false;
let lastActiveTab = null;

// Narrow-tab layout follows the strip's size without forcing layout on every state update.
// The outer size does not depend on the padding `narrow` removes, and the gap between the
// two thresholds keeps a tab from flipping back and forth (that made the strip shake).
const narrowObserver = new ResizeObserver((entries) => {
  for (const e of entries) {
    const w = e.borderBoxSize?.[0]?.inlineSize ?? e.target.offsetWidth;
    const narrow = e.target.classList.contains('narrow');
    if (!narrow && w < 76) e.target.classList.add('narrow');
    else if (narrow && w > 88) e.target.classList.remove('narrow');
  }
});

// Too many tabs to fit: the strip scrolls sideways (wheel or touchpad) with faded edges.
function updateStripOverflow() {
  const t = els.tabs;
  const over = t.scrollWidth > t.clientWidth + 1;
  t.classList.toggle('overflow', over);
  t.classList.toggle('at-start', t.scrollLeft <= 1);
  t.classList.toggle('at-end', t.scrollLeft + t.clientWidth >= t.scrollWidth - 1);
}
function revealActiveTab() {
  if (VERTICAL) return;
  const a = els.tabs.querySelector('.tab.active');
  if (a && els.tabs.scrollWidth > els.tabs.clientWidth) a.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: motionMs(1) ? 'smooth' : 'auto' });
}
// Experimental: the wheel over the tab strip switches tabs (top strip without overflow, and
// the sidebar with Shift held).
let wheelSwitchAt = 0;
els.tabs.addEventListener('wheel', (e) => {
  if (!settings?.labs?.wheel_switches_tabs || !state) return;
  const overflow = VERTICAL ? !e.shiftKey : els.tabs.scrollWidth > els.tabs.clientWidth;
  if (overflow) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  const now = Date.now();
  if (now - wheelSwitchAt < 120) return;
  wheelSwitchAt = now;
  const tabs = spaceTabs().filter((t) => !t.tree_hidden);
  const i = tabs.findIndex((t) => t.id === state.active);
  const next = tabs[(i + (e.deltaY > 0 || e.deltaX > 0 ? 1 : -1) + tabs.length) % tabs.length];
  if (next && next.id !== state.active) {
    activateNow(next.id);
    mizu.send('activate_tab', { id: next.id });
  }
}, { passive: false });
if (!VERTICAL) {
  els.tabs.addEventListener('wheel', (e) => {
    if (els.tabs.scrollWidth <= els.tabs.clientWidth) return;
    e.preventDefault();
    els.tabs.scrollLeft += Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
  }, { passive: false });
  els.tabs.addEventListener('scroll', updateStripOverflow, { passive: true });
  new ResizeObserver(updateStripOverflow).observe(els.tabs);
}
const observeTab = (el) => narrowObserver.observe(el);

// Position of a tab element in the browser's tab list (hidden tabs of collapsed groups and
// group chips are not draggable targets, so on-screen order and list index can differ).
function stripIndex(el) {
  const id = Number(el.dataset.id);
  const i = (state.tabs || []).findIndex((t) => t.id === id);
  return i < 0 ? 0 : i;
}

// Drag to reorder (within the strip). Pinned and unpinned tabs stay in their own groups;
// the browser enforces that too.
function onTabPointerDown(e, el) {
  if (VERTICAL) return onSidebarTabPointerDown(e, el);
  if (e.button !== 0) return;
  const id = Number(el.dataset.id);
  const coord = (ev) => (VERTICAL ? ev.clientY : ev.clientX);
  const startX = coord(e);
  const siblings = [...els.tabs.children].filter((c) => !c._out && c.classList.contains('tab') && !c.classList.contains('g-hidden'));
  const from = siblings.indexOf(el);
  const rects = siblings.map((s) => s.getBoundingClientRect());
  let dragging = false;
  let target = from;
  el.setPointerCapture(e.pointerId);

  const move = (ev) => {
    const dx = coord(ev) - startX;
    if (!dragging && Math.abs(dx) < 5) return;
    if (!dragging) {
      dragging = true;
      el.classList.add('dragging');
    }
    const axis = VERTICAL ? 'translateY' : 'translateX';
    const start = (r) => (VERTICAL ? r.top : r.left);
    const size = (r) => (VERTICAL ? r.height : r.width);
    el.style.transform = `${axis}(${dx}px)`;
    const center = start(rects[from]) + size(rects[from]) / 2 + dx;
    target = from;
    rects.forEach((r, i) => {
      if (i < from && center < start(r) + size(r) / 2) target = Math.min(target, i);
      if (i > from && center > start(r) + size(r) / 2) target = Math.max(target, i);
    });
    const w = size(rects[from]);
    siblings.forEach((s, i) => {
      if (s === el) return;
      let shift = 0;
      if (from < target && i > from && i <= target) shift = -w;
      if (from > target && i < from && i >= target) shift = w;
      s.style.transform = shift ? `${axis}(${shift}px)` : '';
    });
  };
  const up = () => {
    el.removeEventListener('pointermove', move);
    el.removeEventListener('pointerup', up);
    el.removeEventListener('pointercancel', up);
    siblings.forEach((s) => (s.style.transform = ''));
    el.classList.remove('dragging');
    if (dragging) {
      if (target !== from) {
        els.tabs.insertBefore(el, target > from ? siblings[target].nextSibling : siblings[target]);
        mizu.send('move_tab', { id, index: stripIndex(siblings[target]) });
      }
    } else {
      activateNow(id);
      mizu.send('activate_tab', { id });
    }
  };
  el.addEventListener('pointermove', move);
  el.addEventListener('pointerup', up);
  el.addEventListener('pointercancel', up);
}

// Sidebar: pinned tabs are a grid of icons above the list. Dragging a tab onto the grid
// (or the "Drop here to pin" zone when there are no pins yet) pins it; dragging a pin into
// the list unpins it.
function onSidebarTabPointerDown(e, el) {
  if (e.button !== 0) return;
  const id = Number(el.dataset.id);
  const sx = e.clientX;
  const sy = e.clientY;
  const siblings = [...els.tabs.children].filter((c) => !c._out && c.classList.contains('tab') && !c.classList.contains('g-hidden'));
  const from = siblings.indexOf(el);
  const wasPinned = el.classList.contains('pinned');
  let rects = [];
  let dragging = false;
  let target = from;
  let pinTarget = wasPinned;
  let mark = null;
  el.setPointerCapture(e.pointerId);

  const setMark = (m, cls) => {
    if (mark) mark.classList.remove('drop-before', 'drop-after');
    mark = m;
    if (m) m.classList.add(cls);
  };
  const move = (ev) => {
    const dx = ev.clientX - sx;
    const dy = ev.clientY - sy;
    if (!dragging && Math.hypot(dx, dy) < 5) return;
    if (!dragging) {
      dragging = true;
      el.classList.add('dragging');
      if (!wasPinned && !state.tabs.some((t) => t.pinned)) els.pinZone.hidden = false;
      rects = siblings.map((s) => s.getBoundingClientRect());
    }
    el.style.transform = `translate(${dx}px, ${dy}px)`;
    const x = ev.clientX;
    const y = ev.clientY;
    if (!els.pinZone.hidden) {
      const over = y < els.pinZone.getBoundingClientRect().bottom + 4;
      els.pinZone.classList.toggle('over', over);
      if (over) {
        target = 0;
        pinTarget = true;
        setMark(null);
        return;
      }
    }
    let best = -1;
    let bestD = Infinity;
    rects.forEach((r, i) => {
      if (i === from) return;
      const d = Math.hypot(x - Math.max(r.left, Math.min(x, r.right)), y - Math.max(r.top, Math.min(y, r.bottom)));
      if (d < bestD) {
        bestD = d;
        best = i;
      }
    });
    if (best < 0) {
      target = from;
      pinTarget = wasPinned;
      return setMark(null);
    }
    const r = rects[best];
    const pinnedThere = siblings[best].classList.contains('pinned');
    const after = pinnedThere ? x > r.left + r.width / 2 : y > r.top + r.height / 2;
    pinTarget = pinnedThere;
    let index = best + (after ? 1 : 0);
    if (from < index) index -= 1;
    target = index;
    setMark(siblings[best], after ? 'drop-after' : 'drop-before');
  };
  const up = () => {
    el.removeEventListener('pointermove', move);
    el.removeEventListener('pointerup', up);
    el.removeEventListener('pointercancel', up);
    el.style.transform = '';
    el.classList.remove('dragging');
    els.pinZone.hidden = true;
    els.pinZone.classList.remove('over');
    setMark(null);
    if (!dragging) {
      activateNow(id);
      mizu.send('activate_tab', { id });
      return;
    }
    if (pinTarget !== wasPinned) mizu.send('pin_tab', { id, pinned: pinTarget });
    if (target !== from || pinTarget !== wasPinned) {
      const ref = siblings[Math.min(target + (target > from ? 0 : 0), siblings.length - 1)];
      mizu.send('move_tab', { id, index: target === from ? stripIndex(el) : stripIndex(ref) });
    }
  };
  el.addEventListener('pointermove', move);
  el.addEventListener('pointerup', up);
  el.addEventListener('pointercancel', up);
}

// ── Omnibox ─────────────────────────────────────────────────
let suggestions = [];
let selected = -1;
let editing = false;
let blurTimer = 0;

function showUrl() {
  if (editing) return;
  const nav = state?.nav;
  els.address.value = nav ? nav.display : '';
  els.address.classList.toggle('dim-scheme', false);
}

els.address.addEventListener('focus', () => {
  clearTimeout(blurTimer);
  els.omnibox.classList.add('focused');
  requestAnimationFrame(() => els.address.select());
});
els.address.addEventListener('blur', () => {
  els.omnibox.classList.remove('focused');
  blurTimer = setTimeout(() => {
    editing = false;
    suggestions = [];
    selected = -1;
    mizu.send('omnibox_close');
    showUrl();
  }, 180);
});
els.address.addEventListener('input', () => {
  editing = true;
  selected = 0;
  mizu.send('omnibox_input', { text: els.address.value });
});
els.address.addEventListener('keydown', (e) => {
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    if (!suggestions.length) return;
    e.preventDefault();
    const n = suggestions.length;
    selected = e.key === 'ArrowDown' ? (selected + 1) % n : (selected - 1 + n) % n;
    mizu.send('omnibox_highlight', { index: selected });
    return;
  }
  if (e.key === 'Enter') {
    e.preventDefault();
    const text = els.address.value.trim();
    if (!text) return;
    if (e.altKey) {
      mizu.send('open_url', { url: text, disposition: 'new_tab' });
    } else if (editing && suggestions.length && selected >= 0) {
      mizu.send('omnibox_commit', { index: selected });
    } else {
      mizu.send('navigate', { input: text });
    }
    editing = false;
    // A search engine's keyword goes into the box: keep typing there.
    const fill = suggestions[selected]?.kind === 'engine';
    suggestions = [];
    if (!fill) els.address.blur();
    return;
  }
  if (e.key === 'Escape') {
    e.preventDefault();
    if (editing) {
      editing = false;
      suggestions = [];
      mizu.send('omnibox_close');
      showUrl();
      els.address.select();
    } else {
      els.address.blur();
    }
  }
});

// ── Rendering ───────────────────────────────────────────────
const SITE_ICONS = { secure: 'lock', insecure: 'warning', internal: 'drop', file: 'file', other: 'globe' };
let lastSite = '';
let starOn = null;
// The page is drawn in English and translated afterwards: write a label only when it changes,
// or every state update would translate it again.
function label(el, text, attr = 'title') {
  const seen = (el._labels ||= {});
  if (seen[attr] === text) return;
  seen[attr] = text;
  el.setAttribute(attr, text);
}
// The loading bar follows the page's real stages (request sent → response → document ready →
// loaded) and creeps towards the next stage meanwhile, so a slow server looks slow and a fast
// page finishes at once.
const STAGES = [0.1, 0.35, 0.75, 1];
let progTab = null;
let progStage = -1;
let progLoading = false;
function drawProgress(nav) {
  const bar = els.progress;
  const tab = state.active;
  if (tab !== progTab) {
    // Another tab: jump to its state without animating from the old one.
    progTab = tab;
    progStage = -1;
    progLoading = false;
    bar.className = '';
    bar.style.width = '0';
  }
  if (nav.loading) {
    const p = Math.max(0.1, nav.progress || 0.1);
    if (!progLoading) {
      bar.className = '';
      bar.style.width = '0';
      void bar.offsetWidth;
    }
    if (p !== progStage) {
      progStage = p;
      const next = STAGES.find((x) => x > p + 0.001) || 0.97;
      bar.className = 'loading';
      bar.style.width = `${Math.round((p + (next - p) * 0.85) * 100)}%`;
    }
    progLoading = true;
  } else if (progLoading) {
    progLoading = false;
    progStage = -1;
    bar.className = 'done';
    bar.style.width = '100%';
  }
}

function renderNav() {
  const nav = state.nav || {};
  $('back').disabled = !nav.can_go_back;
  $('forward').disabled = !nav.can_go_forward;
  const reload = $('reload');
  const loadingIcon = nav.loading ? 'stop' : 'reload';
  if (reload.dataset.icon !== loadingIcon) {
    reload.dataset.icon = loadingIcon;
    reload.replaceChildren(icon(loadingIcon));
    reload.title = nav.loading ? 'Stop (Esc)' : 'Reload (Ctrl+R)';
  }

  const site = nav.security || 'other';
  if (site !== lastSite) {
    lastSite = site;
    els.site.className = site;
    els.site.replaceChildren(icon(SITE_ICONS[site] || 'globe'));
    els.site.title = {
      secure: 'Connection is secure',
      insecure: 'Connection is not secure',
      internal: 'Mizu page',
      file: 'Local file',
    }[site] || 'Site information';
  }

  els.star.hidden = state.private || !nav.url || nav.security === 'internal';
  if (els.star.classList.toggle('on', !!nav.bookmarked) !== starOn) {
    starOn = !!nav.bookmarked;
    els.star.replaceChildren(icon(starOn ? 'star-filled' : 'star'));
  }

  const install = $('ext-install');
  install.hidden = !nav.store_extension;
  pwBtn.hidden = !(nav.logins > 0);
  label(pwBtn, nav.logins > 1 ? `${nav.logins} saved passwords for this site` : 'Saved password for this site');

  const web = nav.security === 'secure' || nav.security === 'insecure';
  els.shield.hidden = !web;
  els.shield.classList.toggle('active', !!nav.shield);
  els.shield.classList.toggle('off', !nav.shield);
  els.shieldCount.textContent = nav.shield && nav.blocked ? String(nav.blocked > 999 ? '999+' : nav.blocked) : '';
  label(els.shield, nav.shield ? `Mizu Shield: ${nav.blocked || 0} blocked on this page` : 'Mizu Shield is off for this site');

  const zb = $('zoom-badge');
  zb.hidden = !nav.zoom || nav.zoom === (nav.zoom_default || 100);
  zb.textContent = `${nav.zoom}%`;

  drawProgress(nav);

  if (document.activeElement !== els.address) showUrl();
  label(els.address, `Search ${settings?._engine || 'the web'} or enter address`, 'placeholder');
}

const updateBtn = $('update-btn');
updateBtn.addEventListener('click', () => mizu.request('update_install').catch((e) => toast(e.message)));
function renderUpdate() {
  const v = state.update;
  const dl = state.update_progress;
  updateBtn.hidden = !v && !dl;
  updateBtn.classList.toggle('downloading', !v && !!dl);
  if (!v && dl) {
    const pct = Math.round((dl.progress || 0) * 100);
    if (updateBtn.dataset.v !== `dl:${dl.version}`) {
      updateBtn.dataset.v = `dl:${dl.version}`;
      updateBtn.replaceChildren(h('span', { class: 'upd-ring' }, h('i')), h('span', { class: 'upd-pct', text: '0%' }));
    }
    updateBtn.style.setProperty('--p', String(pct));
    updateBtn.querySelector('.upd-pct').textContent = `${pct}%`;
    updateBtn.title = i18n.tr(`Downloading Mizu ${dl.version}: ${pct}%`);
    return;
  }
  updateBtn.style.removeProperty('--p');
  if (v && updateBtn.dataset.v !== v) {
    updateBtn.dataset.v = v;
    updateBtn.replaceChildren(icon('upload', { size: 14 }), h('span', { text: 'Update' }));
    updateBtn.title = `Restart to update to Mizu ${v}`;
  }
}

// Music button: shown while any tab has media; three bars dance while something plays.
function renderMedia() {
  if (!mediaBtn) return;
  const m = state.media || {};
  mediaBtn.hidden = !m.on || !m.count || settings?.appearance?.toolbar_media === false;
  mediaBtn.classList.toggle('playing', !!m.playing);
  label(mediaBtn, m.playing ? 'Music and video: playing' : 'Music and video');
}

function renderDownloads() {
  renderMedia();
  if (!SIDEBAR) {
    const appWin = !!state.app;
    if (document.body.classList.contains('app-window') !== appWin) {
      document.body.classList.toggle('app-window', appWin);
      if (appWin && !document.getElementById('app-title')) {
        document.getElementById('tabstrip').prepend(h('div', { id: 'app-title' }, h('img', { src: '/_/logo.svg', alt: '' }), h('span', { text: 'Mizu' })));
      }
      reportMetrics();
    }
  }
  const d = state.downloads || {};
  els.downloads.hidden = !d.any && settings?.appearance?.toolbar_downloads !== 'always';
  els.downloads.classList.toggle('active', d.active > 0);
  const p = d.active > 0 && d.progress >= 0 ? d.progress : d.active > 0 ? 0.08 : 0;
  els.ring.style.strokeDashoffset = String(97.4 * (1 - p));
  els.downloads.title = d.active ? `Downloads — ${d.active} in progress` : 'Downloads (Ctrl+J)';
}

function renderBookmarks() {
  const items = state.bookmarks || [];
  const other = state.bookmarks_other || 0;
  // The bar appears with the first bookmark on it; a bar holding only "Other bookmarks"
  // would be a whole empty row (those stay one click away in the bookmarks manager).
  const show = !state.private && settings?.appearance?.show_bookmarks_bar !== false && items.length > 0;
  const changed = els.bookmarks.hidden === show;
  els.bookmarks.hidden = !show;
  els.toolbar.classList.toggle('no-bookmarks', !show);
  if (changed) reportMetrics();
  if (!show) return;
  const sig = JSON.stringify(items) + other;
  if (els.bookmarks._sig === sig) return;
  els.bookmarks._sig = sig;
  els.bookmarks.replaceChildren();
  for (const b of items) {
    const isFolder = b.kind === 'folder';
    const el = h('button', { class: 'bm', translate: 'no', title: isFolder ? b.title : `${b.title}\n${b.url}` }, icon(isFolder ? 'folder' : 'bookmark'), h('span', { text: b.title || b.url }));
    el.addEventListener('click', (e) => {
      if (isFolder) mizu.send('open_url', { url: `mizu://bookmarks/#${b.id}`, disposition: 'current' });
      else mizu.send('open_url', { url: b.url, disposition: e.ctrlKey ? 'background' : e.shiftKey ? 'new_window' : 'current' });
    });
    el.addEventListener('auxclick', (e) => {
      if (e.button === 1 && !isFolder) mizu.send('open_url', { url: b.url, disposition: 'background' });
    });
    el.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      mizu.send('show_flyout', { kind: 'bookmark_menu', anchor: { x: e.clientX, y: e.clientY, width: 1, height: 1 }, tab_id: b.id });
    });
    els.bookmarks.append(el);
  }
  if (other > 0) {
    // Everything not on the bar lives in "Other bookmarks", at the far end like Chrome.
    els.bookmarks.append(h('div', { class: 'bm-spacer' }));
    const el = h('button', { class: 'bm bm-other', title: 'Other bookmarks' }, icon('folder'), h('span', { text: 'Other bookmarks' }));
    el.addEventListener('click', () => mizu.send('open_url', { url: 'mizu://bookmarks/#2', disposition: 'current' }));
    els.bookmarks.append(el);
  }
}

function renderSidebar() {
  document.documentElement.toggleAttribute('data-private', !!state.private);
  document.body.classList.toggle('collapsed', !!settings?.appearance?.sidebar_collapsed);
  const c = document.querySelector('.vt-collapse');
  if (c) c.title = settings?.appearance?.sidebar_collapsed ? 'Expand sidebar' : 'Collapse sidebar';
  const n = document.querySelector('.vt-count');
  const count = spaceTabs().length;
  if (n) n.textContent = `${count} ${count === 1 ? 'tab' : 'tabs'}`;
  renderTabs();
}

// With tabs in the sidebar there is no tab strip: the toolbar becomes the title bar, holding
// the window buttons (one row, like other browsers with vertical tabs).
let chromePlacement = null;
function placeChromeParts() {
  if (chromePlacement === sideLayout) return;
  chromePlacement = sideLayout;
  const strip = $('tabstrip');
  if (sideLayout) {
    els.toolbar.prepend($('private-badge'));
    els.toolbar.append($('toast'), $('caption'));
  } else {
    strip.prepend($('private-badge'));
    strip.append($('toast'), $('caption'));
  }
}

// Switching tabs should feel instant: draw the clicked tab as active with its address
// right away; the browser's state (back/forward, bookmark, Shield count) follows a frame later.
function activateNow(id) {
  if (!state || state.active === id) return;
  const t = state.tabs.find((x) => x.id === id);
  if (!t) return;
  const url = t.url || '';
  const security = t.internal ? 'internal' : url.startsWith('https://') ? 'secure' : url.startsWith('http://') ? 'insecure' : url.startsWith('file:') ? 'file' : 'other';
  state = {
    ...state,
    active: id,
    nav: { url, display: url.startsWith('mizu://newtab') ? '' : url, security, loading: t.loading, zoom: state.nav?.zoom, zoom_default: state.nav?.zoom_default },
  };
  render();
}

let lastActiveRendered = null;
function render() {
  if (!state) return;
  if (SIDEBAR) return renderSidebar();
  els.app.classList.toggle('side-tabs', sideLayout);
  placeChromeParts();
  // A different tab is active: whatever was typed belonged to the old one.
  if (state.active !== lastActiveRendered) {
    if (lastActiveRendered !== null && find?.open) find.hide();
    lastActiveRendered = state.active;
    editing = false;
    showUrl();
    if (document.activeElement === els.address) els.address.select();
  }
  document.documentElement.toggleAttribute('data-private', !!state.private);
  const badge = $('private-badge');
  badge.hidden = !state.private;
  if (state.private && !badge.childElementCount) badge.append(icon('private'), h('span', { text: 'Private' }));
  $('cap-max').replaceChildren(icon(state.maximized ? 'restore' : 'maximize'));
  $('cap-max').title = state.maximized ? 'Restore' : 'Maximize';
  if (!sideLayout) renderTabs();
  else renderSpaces();
  renderNav();
  renderDownloads();
  renderUpdate();
  $('menu').classList.toggle('open', !!state.menu_open);
  renderBookmarks();
  reportMetrics();
}

function applySettings(s) {
  settings = s;
  theme.apply(s, { private: state?.private, translucent: !SIDEBAR });
  $('home').hidden = !s.appearance?.show_home_button;
  els.star.hidden = s.appearance?.toolbar_star === false;
  els.shield.hidden = s.appearance?.toolbar_shield === false;
  if (state) {
    renderDownloads();
  }
  const side = s.appearance?.tab_layout === 'side';
  if (!SIDEBAR && side !== sideLayout) {
    sideLayout = side;
    // Switching layouts: rebuild the strip from scratch next time it is shown.
    lastOrder = '';
    rendered = false;
    for (const el of tabEls.values()) el.remove();
    tabEls.clear();
  }
  if (state) render();
}

// ── Browser events ──────────────────────────────────────────
// Many state updates can arrive per frame (loading, titles, favicons): render once per frame.
let renderQueued = false;
mizu.on('state', (m) => {
  state = m.state;
  if (renderQueued) return;
  renderQueued = true;
  requestAnimationFrame(() => {
    renderQueued = false;
    render();
  });
});
mizu.on('favicon', (m) => {
  if (m.data) favicons.set(m.id, m.data);
  else favicons.delete(m.id);
  const el = tabEls.get(m.id);
  const t = state?.tabs.find((x) => x.id === m.id);
  if (el && t) fillTab(el, t);
});
mizu.on('suggestions', (m) => {
  suggestions = m.items || [];
  selected = suggestions.length ? 0 : -1;
});
mizu.on('settings', (m) => applySettings(m.settings));
mizu.on('focus_omnibox', () => {
  if (SIDEBAR) return;
  els.address.focus();
  els.address.select();
});
mizu.on('toast', (m) => !SIDEBAR && toast(m.message));
mizu.on('focus_content', () => {
  if (SIDEBAR) return;
  editing = false;
  els.address.blur();
  showUrl();
});
mizu.on('fill_address', (m) => {
  if (SIDEBAR) return;
  els.address.focus();
  clearTimeout(blurTimer);
  editing = true;
  selected = 0;
  els.address.value = m.text;
  requestAnimationFrame(() => els.address.setSelectionRange(m.text.length, m.text.length));
  mizu.send('omnibox_input', { text: m.text });
});
mizu.on('copy_text', (m) => {
  if (SIDEBAR) return;
  navigator.clipboard.writeText(m.text).then(
    () => toast(`Copied: ${m.text}`),
    () => toast('Could not copy'),
  );
  editing = false;
  els.address.blur();
});

// ── Find in page ────────────────────────────────────────────
// A slim row under the toolbar; the engine highlights matches in the page.
const find = (() => {
  const bar = document.getElementById('findbar');
  if (!bar) return null;
  const input = h('input', { type: 'text', spellcheck: 'false', autocomplete: 'off', placeholder: 'Find on page', 'aria-label': 'Find on page' });
  const count = h('span', { class: 'find-count' });
  const btn = (ic, title, fn) => {
    const b = h('button', { class: 'icon-btn find-btn', title }, icon(ic));
    b.addEventListener('click', fn);
    return b;
  };
  let caseSensitive = false;
  const caseBtn = h('button', { class: 'find-case', title: 'Match case', 'aria-pressed': 'false', text: 'Aa' });
  caseBtn.addEventListener('click', () => {
    caseSensitive = !caseSensitive;
    caseBtn.classList.toggle('on', caseSensitive);
    caseBtn.setAttribute('aria-pressed', String(caseSensitive));
    search();
    input.focus();
  });
  const prev = btn('chevron-down', 'Previous match (Shift+Enter)', () => step(false));
  prev.classList.add('up');
  const next = btn('chevron-down', 'Next match (Enter)', () => step(true));
  const close = btn('close', 'Close (Esc)', () => hide());
  bar.append(h('div', { class: 'find-box' }, icon('search'), input, count, caseBtn), prev, next, close);

  let timer = 0;
  let open = false;
  function search() {
    clearTimeout(timer);
    timer = setTimeout(() => mizu.send('find', { text: input.value, case_sensitive: caseSensitive }), 120);
  }
  function step(forward) {
    if (!input.value) return;
    mizu.send('find_next', { forward });
  }
  function show(stepDir) {
    if (!open) {
      open = true;
      bar.hidden = false;
      reportMetrics();
      if (input.value) search();
    } else if (stepDir !== undefined && stepDir !== null) {
      step(stepDir);
    }
    // The toolbar view gets keyboard focus from Windows a moment after this message, so
    // focus again once it has it.
    const grab = () => {
      if (!open) return;
      input.focus();
      input.select();
    };
    grab();
    window.addEventListener('focus', grab, { once: true });
    setTimeout(grab, 60);
    setTimeout(grab, 200);
  }
  function hide() {
    if (!open) return;
    open = false;
    bar.hidden = true;
    count.textContent = '';
    bar.classList.remove('none');
    reportMetrics();
    mizu.send('find_close');
  }
  input.addEventListener('input', search);
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      step(!e.shiftKey);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      hide();
    }
  });
  mizu.on('find_show', (m) => !SIDEBAR && show(m.step));
  mizu.on('find_result', (m) => {
    if (!open) return;
    const none = !!input.value && m.count === 0;
    bar.classList.toggle('none', none);
    count.textContent = !input.value ? '' : m.count ? `${m.active || 0} / ${m.count}` : 'No matches';
  });
  return { hide, get open() { return open; } };
})();
mizu.on('download_started', () => !SIDEBAR && flyout('downloads', els.downloads));

window.addEventListener('keydown', (e) => {
  // Keep browser shortcuts inside the chrome from triggering page-like behaviour.
  if (e.key === 'F5' || (e.ctrlKey && e.key.toLowerCase() === 'r')) e.preventDefault();
});
document.addEventListener('contextmenu', (e) => {
  if (e.target !== els.address) e.preventDefault();
});

mizu.request('ready').then((info) => {
  applySettings(info.settings);
  if (info.private) document.documentElement.dataset.private = '';
});
