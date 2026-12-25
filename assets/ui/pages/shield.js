// Mizu Shield dashboard: how much was blocked (today, this month, in total), a 30-day timeline,
// the sites where the most was blocked and the trackers blocked most often. Everything here is
// counted and kept on this device only.
'use strict';

const main = document.getElementById('main');
const fmt = (n) => Number(n || 0).toLocaleString(document.documentElement.lang || undefined);

const stat = (value, label) => h('div', { class: 'stat' }, h('b', { text: fmt(value) }), h('span', { text: label }));

// Thirty bars, one per day; the tallest fills the height. Hover shows the date and count.
function timeline(days) {
  const max = Math.max(1, ...days.map((d) => d[1]));
  const lang = document.documentElement.lang || undefined;
  const label = (iso) => new Date(`${iso}T12:00:00Z`).toLocaleDateString(lang, { day: 'numeric', month: 'short' });
  const bars = h('div', { class: 'sh-bars', role: 'img', 'aria-label': i18n.tr('Blocked per day, last 30 days') },
    ...days.map(([day, n], i) => h('div', { class: `sh-bar${i === days.length - 1 ? ' today' : ''}`, title: `${label(day)} — ${fmt(n)}` },
      h('span', { style: { height: `${n ? Math.max(4, (100 * n) / max) : 0}%` } }))));
  return h('section', { class: 'card sh-time' },
    h('div', { class: 'sh-card-head' }, h('h2', { text: 'Last 30 days' }), h('span', { class: 'muted', text: i18n.tr(`Most in a day: ${fmt(max === 1 && !days.some((d) => d[1]) ? 0 : max)}`) })),
    days.some((d) => d[1]) ? bars : h('div', { class: 'sh-none' }, icon('shield-check', { size: 26 }), h('span', { text: 'Nothing blocked yet. Open a few sites and the chart fills up.' })),
    h('div', { class: 'sh-axis' }, h('span', { text: label(days[0][0]) }), h('span', { text: 'Today' })));
}

function ranked(title, rows, empty, linkFor) {
  const box = h('section', { class: 'card sh-list' }, h('h2', { text: title }));
  if (!rows.length) {
    box.append(h('p', { class: 'note', text: empty }));
    return box;
  }
  const max = Math.max(1, ...rows.map((r) => r[1]));
  for (const [host, n] of rows) {
    const row = h(linkFor ? 'button' : 'div', { class: `list-row${linkFor ? ' link' : ''}` },
      letterAvatar(`https://${host}`, host),
      h('div', { class: 'main', translate: 'no' }, h('div', { class: 't', text: host }), h('div', { class: 'meter' }, h('div', { style: { width: `${(100 * n) / max}%` } }))),
      h('span', { class: 'when', text: fmt(n) }));
    if (linkFor) row.addEventListener('click', () => mizu.send('open_url', { url: linkFor(host), disposition: 'current' }));
    box.append(row);
  }
  return box;
}

// Ads, analytics, social networks: what was blocked since Mizu started.
const KINDS = [['ads', 'Ads'], ['analytics', 'Analytics'], ['social', 'Social networks'], ['other', 'Other']];
function kinds(counts) {
  const sum = counts.reduce((a, b) => a + b, 0);
  if (!sum) return null;
  return h('section', { class: 'card sh-kinds' },
    h('h2', { text: 'What it was, this session' }),
    h('div', { class: 'sh-kbar' }, ...KINDS.map(([k], i) => (counts[i] ? h('i', { class: `kd-${k}`, style: { flexGrow: String(counts[i]) } }) : null))),
    h('div', { class: 'sh-klegend' }, ...KINDS.map(([k, name], i) => h('div', null, h('i', { class: `kd-${k}` }), h('span', { text: name }), h('b', { text: fmt(counts[i]) }), h('small', { translate: 'no', text: `${Math.round((100 * counts[i]) / sum)}%` })))));
}

const go = (url) => mizu.send('open_url', { url, disposition: 'current' });
// One line of protection; a click opens where it is set.
function guard(ic, title, text, state, on, url) {
  return h('button', { class: `sh-guard${on ? ' on' : ''}`, onclick: () => go(url) },
    h('span', { class: 'sg-ic' }, icon(ic, { size: 18 })),
    h('span', { class: 'sg-txt' }, h('b', { text: title }), h('span', { text })),
    h('span', { class: `pill ${on ? 'ok' : 'bad'}`, text: state }));
}

async function render() {
  const s = await mizu.request('shield_stats');
  const level = { off: 'Off', basic: 'Basic', balanced: 'Balanced', strict: 'Strict' }[s.tracking_prevention] || s.tracking_prevention;
  const days = s.days || [];
  const today = days.length ? days[days.length - 1][1] : 0;

  const settingsBtn = h('button', { class: 'btn', text: 'Shield settings' });
  settingsBtn.addEventListener('click', () => mizu.send('open_url', { url: 'mizu://settings/#shield', disposition: 'current' }));
  const update = h('button', { class: 'btn', text: 'Update filter lists' });
  update.addEventListener('click', () => {
    mizu.send('filters_update', { force: true });
    update.disabled = true;
    update.textContent = i18n.tr('Updating…');
  });
  const onOff = (on) => (on ? 'On' : 'Off');
  const fp = { standard: 'Standard', strict: 'Strict', off: 'Off' }[s.fingerprinting] || s.fingerprinting;

  main.replaceChildren(
    h('div', { class: 'page sh' },
      pageHead('Mizu Shield', update, settingsBtn),
      h('section', { class: `sh-hero${s.enabled ? '' : ' off'}` },
        h('div', { class: 'sh-badge' }, icon(s.enabled ? 'shield-check' : 'shield-off', { size: 40 })),
        h('div', { class: 'sh-total' }, h('b', { text: fmt(s.lifetime) }), h('span', { text: 'ads and trackers blocked in total' })),
        h('div', { class: 'sh-nums' },
          stat(today, 'today'), stat(s.month, 'in 30 days'), stat(s.session, 'this session'), stat(s.rules, 'filter rules'))),
      days.length ? timeline(days) : null,
      kinds(s.kinds || [0, 0, 0, 0]),
      h('div', { class: 'sh-cols' },
        ranked('Sites where the most was blocked', s.sites || [], 'Nothing blocked yet. Sites you visit appear here with how much Shield stopped on them.', (host) => `mizu://site/?host=${encodeURIComponent(host)}`),
        ranked('Blocked most often this session', s.top || [], 'Nothing blocked yet in this session.')),
      h('section', { class: 'card' },
        h('h2', { text: 'Protection' }),
        h('div', { class: 'sh-guards' },
          guard('shield-check', 'Ad & tracker blocking', 'Network rules, element hiding and scriptlets, like uBlock Origin.', onOff(s.enabled), s.enabled, 'mizu://settings/#shield'),
          guard('external', 'Clean links', 'Links open without utm_source, gclid and other tracking parameters.', onOff(s.strip_tracking), s.strip_tracking, 'mizu://settings/#shield'),
          guard('eye', 'Fingerprinting defence', 'Sites get slightly different device details each session.', fp, s.fingerprinting !== 'off', 'mizu://settings/#privacy'),
          guard('lock', 'HTTPS-First', 'Sites open over a secure connection when they have one.', onOff(s.https_first), s.https_first, 'mizu://settings/#privacy'),
          guard('cookie', 'Third-party cookies', 'Other companies on a page cannot keep cookies about you.', s.third_party_cookies ? 'Blocked' : 'Allowed', s.third_party_cookies, 'mizu://settings/#privacy'),
          guard('globe', 'Engine tracking prevention', 'Restricts storage access for known trackers.', level, s.tracking_prevention !== 'off', 'mizu://settings/#privacy'))),
      h('section', { class: 'card' },
        h('h2', { text: 'Your changes' }),
        h('div', { class: 'setting' }, h('div', { class: 'txt' }, h('div', { class: 't', text: 'My rules' }), h('div', { class: 'd', text: 'Elements you hid and rules you wrote. To hide something, open the Shield panel on a site.' })), h('button', { class: 'btn', text: String(s.my_rules || 0), title: 'Shield settings', onclick: () => go('mizu://settings/#shield') })),
        h('div', { class: 'setting' }, h('div', { class: 'txt' }, h('div', { class: 't', text: 'Sites where Shield is off' }),
          s.allowlist.length ? h('div', { class: 'sh-allow', translate: 'no' }, ...s.allowlist.map((x) => h('button', { class: 'pill', text: x, onclick: () => go(`mizu://site/?host=${encodeURIComponent(x)}`) }))) : h('div', { class: 'd', text: 'None' })))),
      h('p', { class: 'muted', text: 'Statistics are kept on this device only. Mizu Shield cannot make you anonymous: websites can still see your IP address and recognise you when you sign in.' }),
    ),
  );
}

mizu.on('toast', (m) => {
  showToast(m.message);
  render();
});
bootPage(render);
