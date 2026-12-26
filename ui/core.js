/* The drive as the interface sees it. Every number comes from the app's commands (docs/COMMANDS.md);
   the events (reset, bin, back, empty) are what the pictures listen to. */
const Q = new URLSearchParams(location.search), TAURI = window.__TAURI__;
const GB = 1e9;
const DEV = /Android/i.test(navigator.userAgent) || Q.get('d') === 'phone' ? 'phone' : 'laptop';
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
  const S = { cap: 0, free: 0, low: false, partial: false, unreadable: 0, areas: {}, apps: [], appsHidden: false, week: null, items: [] };
  const byId = new Map(), from = new Map(), bin = []; // from: bin entry id -> the finding it came from
  let api = null, ready = false, scanning = false;

  const here = g => S.items.filter(x => x.at === 'here' && (!g || x.g === g)).sort((a, b) => b.gb - a.gb);
  const finding = f => ({ g: G[f.group] ? f.group : 'old', area: f.area, n: f.name, gb: f.bytes / GB, note: f.note || '', path: f.path, to: f.estimate ? f.estimate / GB : 0, sure: f.sure, thumb: f.thumb, kept: f.kept, set: f.set, keep: f.keep, at: 'here' });
  function apply(view, entries, fresh) {
    if (fresh) { S.items.length = 0; byId.clear(); }
    S.cap = view.disk.capacity / GB; S.free = view.disk.free / GB; S.low = view.disk.low; S.week = view.week; S.partial = view.scannedAt === null; S.unreadable = view.unreadable;
    S.areas = Object.fromEntries(view.areas.map(a => [a.area, a.bytes / GB]));
    S.appsHidden = !!view.appsHidden; S.apps = (view.apps || []).map(a => [a.name, a.bytes / GB]);
    if (view.unscanned) S.areas[S.appsHidden ? 'Apps and system' : 'System'] = view.unscanned / GB; // never called System while apps are in it
    const listed = new Set();
    for (const f of view.findings) {
      let x = byId.get(f.id); if (!x) { x = { id: f.id }; byId.set(f.id, x); S.items.push(x); }
      Object.assign(x, finding(f)); listed.add(f.id);
    }
    for (const x of S.items) if (x.at === 'here' && !listed.has(x.id)) x.at = 'out';
    bin.length = 0;
    for (const b of entries) bin.push({ id: b.id, n: b.name, path: b.path, gb: b.bytes / GB, days: b.daysLeft, x: from.get(b.id) });
    ready = true;
  }
  const read = () => Promise.all([api.invoke('state'), api.invoke('bin_list')]);
  const places = () => new Map(S.items.map(x => [x, x.at]));
  const came = was => [...was].filter(([x, at]) => at !== 'here' && x.at === 'here').map(([x]) => x);

  /* the commands that change the drive; each says what moved so the city can show it */
  async function clean(xs) {
    const r = await api.invoke('bin_findings', { ids: xs.map(x => x.id) });
    const failed = new Set(r.failed.map(f => f.id)), done = xs.filter(x => !failed.has(x.id));
    for (const e of r.added) { const x = done.length === 1 ? done[0] : done.find(d => d.path === e.path || d.set.some(s => s.path === e.path)); if (x) from.set(e.id, x); }
    done.forEach(x => { x.at = 'bin'; });
    apply(...await read());
    if (done.length) say('bin', done);
    return { done: done.map(x => x.id), failed: r.failed, entries: r.added.map(e => e.id) };
  }
  async function restore(ids) {
    const was = places(), r = await api.invoke('bin_restore', { ids });
    apply(...await read());
    say('back', came(was));
    return { done: r.restored, failed: r.failed };
  }
  async function empty(ids) {
    const r = await api.invoke('bin_empty', { ids });
    apply(...await read());
    const gone = S.items.filter(x => x.at === 'bin' && !bin.some(e => e.x === x));
    gone.forEach(x => { x.at = 'gone'; });
    say('empty', gone);
    return { freed: r.freed / GB, failed: [] };
  }
  async function choose(x, keep) { Object.assign(x, finding(await api.invoke('choose_keepers', { id: x.id, keep }))); say('change'); }
  async function arrived(view) { scanning = false; apply(view, await api.invoke('bin_list'), true); say('reset'); }
  async function measureApps() { // back from Android's usage access page
    if (scanning) return;
    const view = await api.invoke('apps_refresh');
    if (!view.appsHidden) await arrived(view);
  }
  async function scan() {
    if (scanning) return; scanning = true; say('progress', null);
    try { await api.invoke('scan_start'); } catch (e) { scanning = false; say('failed', String(e)); }
  }
  async function begin() { // after permission: show the last scan of this run, else scan
    const view = await api.invoke('state');
    if (view.scannedAt !== null) await arrived(view);
    else if (view.scanning) { scanning = true; say('progress', null); }
    else await scan();
  }
  async function check() {
    if (!(await api.invoke('permission_check')).granted) return say('need');
    await begin();
  }
  async function start() {
    try {
      if (TAURI) api = { invoke: TAURI.core.invoke, listen: TAURI.event.listen };
      else if (Q.has('demo')) api = await import('./demo.js'); // made-up files, only when asked for
      else return say('failed', 'Open this inside the Sweep app.');
      await api.listen('scan-progress', e => { if (scanning) say('progress', e.payload); });
      for (const k of ['scan-done', 'scan-cancelled']) await api.listen(k, e => arrived(e.payload).catch(err => say('failed', String(err))));
      await api.listen('scan-failed', e => { scanning = false; say('failed', e.payload.message); });
      await check();
      if ((await api.invoke('update_settings_get')).autoCheck) { const u = await api.invoke('update_check'); if (u.available) say('update', u); }
    } catch (e) { if (ready) console.warn(e); else say('failed', String(e)); }
  }

  return {
    S, bin, here, sum, on, say, start, scan, check,
    measureApps, ready: () => ready, scanning: () => scanning,
    free: () => S.free, binGb: () => sum(bin), area: a => S.areas[a] || 0,
    gain: xs => sum(xs, x => x.to ? Math.max(0, x.gb - x.to) : x.gb),
    could: () => sum(Object.keys(G), g => sum(here(g), x => x.to ? Math.max(0, x.gb - x.to) : x.gb)),
    invoke: (cmd, args) => api.invoke(cmd, args),
    clean, restore, empty, choose,
  };
})();

function loop(draw) { // window.frozen stops the clock, tick(seconds) steps it, for pictures
  let last = 0, t = 0; const one = dt => { t += dt; draw(dt, t); };
  window.tick = (s, dt = 1 / 30) => { for (let i = 0; i < s / dt; i++) one(dt); };
  const f = now => { requestAnimationFrame(f); const dt = Math.min(.05, (now - last) / 1000); last = now; if (!document.hidden && !window.frozen && dt > 0) one(dt); }; requestAnimationFrame(f);
}
