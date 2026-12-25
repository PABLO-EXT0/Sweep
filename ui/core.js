/* The drive as the interface sees it. Every number comes from the app's commands;
   the events (reset, bin, back, empty) are what the pictures listen to. */
const Q = new URLSearchParams(location.search), TAURI = window.__TAURI__;
const GB = 1e9;
let DEV = 'laptop'; // 'phone' or 'laptop', told by the first state
const G = {
  big:  { n: 'Big videos', c: '#ff7a59', d: '#a93f27', why: 'The largest videos you have. VidSize makes them smaller and they still look good.' },
  twin: { n: 'Saved twice', c: '#f2c14e', d: '#96701c', why: 'Exact copies. The other one stays where it is.' },
  old:  { n: 'Old downloads', c: '#45b8a6', d: '#1f6e63', why: 'Downloads you have not changed for months.' },
  left: { n: 'App leftovers', c: '#7391f2', d: '#475a9c', why: 'Caches, and folders from apps you removed.' },
  blur: { n: 'Blurry or alike', c: '#ef7fa8', d: '#9a3d61', why: 'The best of each set stays.' },
};
const still = matchMedia('(prefers-reduced-motion: reduce)').matches;

const core = (() => {
  const L = {}, on = (k, f) => (L[k] ||= []).push(f), say = (k, v) => { (L[k] || []).forEach(f => f(v)); (L.any || []).forEach(f => f()); };
  const sum = (a, f = x => x.gb) => a.reduce((t, x) => t + f(x), 0);
  const S = { cap: 0, free: 0, areas: {}, week: null, items: [] };
  const byId = new Map(), from = new Map(), bin = []; // from: bin entry id -> the finding it came from
  let api = null, ready = false, scanning = false;

  const here = g => S.items.filter(x => x.at === 'here' && (!g || x.g === g)).sort((a, b) => b.gb - a.gb);
  function apply(state, fresh) {
    if (fresh) { S.items.length = 0; byId.clear(); }
    DEV = state.platform === 'android' ? 'phone' : 'laptop';
    S.cap = state.capacity / GB; S.free = state.free / GB; S.used = state.used / GB; S.week = state.week;
    S.areas = Object.fromEntries(state.areas.map(a => [a.name, a.bytes / GB]));
    const listed = new Set();
    for (const f of state.findings) {
      let x = byId.get(f.id); if (!x) { x = { id: f.id }; byId.set(f.id, x); S.items.push(x); }
      Object.assign(x, { g: G[f.group] ? f.group : 'old', area: f.area, n: f.name, gb: f.bytes / GB, note: f.note || '', to: f.estimate ? f.estimate / GB : 0, keep: f.keep || '', sure: f.sure !== false, at: 'here' });
      listed.add(f.id);
    }
    for (const x of S.items) if (x.at === 'here' && !listed.has(x.id)) x.at = 'out';
    bin.length = 0;
    for (const b of state.bin) bin.push({ id: b.id, n: b.name, gb: b.bytes / GB, days: b.days_left, x: from.get(b.id) });
    ready = true;
  }
  /* one command that changes the drive; says what moved so the city can show it */
  async function act(cmd, args) {
    const was = new Map(S.items.map(x => [x, x.at])), old = new Set(bin.map(e => e.id));
    const r = await api.invoke(cmd, args), done = new Set(r.done);
    if (cmd === 'clean') for (const x of S.items) if (done.has(x.id)) x.at = 'bin';
    apply(r.state);
    const went = [...was].filter(([x, at]) => at === 'here' && x.at !== 'here').map(([x]) => x);
    const came = [...was].filter(([x, at]) => at !== 'here' && x.at === 'here').map(([x]) => x);
    const entries = bin.filter(e => !old.has(e.id));
    if (cmd === 'clean') for (const e of entries) { const x = went.find(w => w.n === e.n) || went[0]; if (x) { from.set(e.id, x); e.x = x; } }
    const gone = cmd === 'bin_empty' ? S.items.filter(x => x.at === 'bin' && !bin.some(e => e.x === x)) : [];
    gone.forEach(x => { x.at = 'gone'; });
    if (cmd === 'clean' && went.length) say('bin', went);
    else if (cmd === 'bin_restore') say('back', came);
    else if (cmd === 'bin_empty') say('empty', gone);
    else say('change');
    return { done: r.done, failed: r.failed || [], freed: (r.freed || 0) / GB, entries: entries.map(e => e.id) };
  }
  async function scan() {
    if (scanning) return; scanning = true; say('progress', { files: 0, bytes: 0 });
    try { await api.invoke('start_scan'); } catch (e) { scanning = false; say('failed', String(e)); }
  }
  async function begin() { // after permission: use the last scan of this run, else scan
    const state = await api.invoke('get_state');
    if (state) { apply(state, true); say('reset'); } else await scan();
  }
  async function check() {
    const p = await api.invoke('permission');
    if (!p.granted) return say('need');
    await begin();
  }
  async function start() {
    try {
      if (TAURI) api = { invoke: TAURI.core.invoke, listen: TAURI.event.listen };
      else if (Q.has('demo')) api = await import('./demo.js'); // made-up files, only when asked for
      else return say('failed', 'Open this inside the Sweep app.');
      await api.listen('scan-progress', e => { if (scanning) say('progress', e.payload); });
      await api.listen('scan-done', e => { scanning = false; apply(e.payload, true); say('reset'); });
      await api.listen('scan-failed', e => { scanning = false; say('failed', e.payload.message); });
      await api.listen('update-progress', e => say('updating', e.payload.percent));
      await check();
      const u = await api.invoke('check_update').catch(() => null); if (u) say('update', u);
    } catch (e) { say('failed', String(e)); }
  }

  return {
    S, bin, here, sum, on, say, start, scan, check,
    ready: () => ready, scanning: () => scanning,
    free: () => S.free, binGb: () => sum(bin), area: a => S.areas[a] || 0,
    gain: xs => sum(xs, x => x.to ? Math.max(0, x.gb - x.to) : x.gb),
    could: () => sum(Object.keys(G), g => sum(here(g), x => x.to ? Math.max(0, x.gb - x.to) : x.gb)),
    invoke: (cmd, args) => api.invoke(cmd, args),
    clean: xs => act('clean', { ids: xs.map(x => x.id) }),
    restore: ids => act('bin_restore', { ids }),
    empty: () => act('bin_empty', { ids: null }),
  };
})();

function loop(draw) { // window.frozen stops the clock, tick(seconds) steps it, for pictures
  let last = 0, t = 0; const one = dt => { t += dt; draw(dt, t); };
  window.tick = (s, dt = 1 / 30) => { for (let i = 0; i < s / dt; i++) one(dt); };
  const f = now => { requestAnimationFrame(f); const dt = Math.min(.05, (now - last) / 1000); last = now; if (!document.hidden && !window.frozen && dt > 0) one(dt); }; requestAnimationFrame(f);
}
