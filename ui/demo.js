/* A made-up drive that answers like the real app, for trying the interface in a browser:
   index.html?demo&d=phone  (also &s=need, &s=fail, &s=empty, &s=week-none). No real file is touched. */
const Q = new URLSearchParams(location.search), PHONE = Q.get('d') === 'phone', KIND = Q.get('s');
const G = 1e9, L = {};
const f = (group, area, name, gb, note, x) => ({ group, area, name, bytes: Math.round(gb * G), note, ...x });
const to = gb => ({ estimate: gb * G });
const DATA = PHONE ? { cap: 113, areas: { Videos: 36, Photos: 27, Apps: 20, System: 16, Downloads: 7, Chats: 3 }, items: [
  f('big', 'Videos', 'School play.mp4', 7.8, '4K, 21 min', to(2.2)), f('big', 'Videos', 'Beach walk.mp4', 4.6, '4K, 12 min', to(1.3)), f('big', 'Videos', 'Football match.mp4', 3.9, '1080p, 45 min', to(1.2)), f('big', 'Videos', 'Skate tricks.mp4', 2.7, '4K, 7 min', to(.8)),
  f('twin', 'Chats', 'Chat video.mp4', 1.4, '', { keep: 'Videos/Chat video.mp4' }), f('twin', 'Downloads', 'Beach walk (1).mp4', .9, '', { keep: 'Videos/Beach walk.mp4' }),
  f('old', 'Downloads', 'Offline map.zip', 1.8, '4 months old'), f('old', 'Downloads', 'Old app.apk', 1.1, '6 months old'), f('old', 'Downloads', 'Scans.pdf', .4, '9 months old'),
  f('left', 'Apps', 'Folder of a removed game', 2.3, 'The game is gone'), f('left', 'Apps', 'Old podcast episodes', 1.2, 'The app is gone', { sure: false }),
  f('blur', 'Photos', 'Cat on the sofa', .7, '44 almost the same'), f('blur', 'Photos', 'Sunset', .5, '31 almost the same') ] }
: { cap: 476, areas: { Videos: 148, Games: 112, Downloads: 61, Apps: 46, Photos: 38, System: 32, Documents: 14 }, items: [
  f('big', 'Videos', 'Mountain holiday.mov', 18.4, '4K, 52 min', to(4.9)), f('big', 'Videos', 'Drone footage.mp4', 14.2, '4K, 31 min', to(3.8)), f('big', 'Videos', 'Screen recording.mkv', 9.6, '1080p', to(1.9)), f('big', 'Videos', 'Concert.mp4', 8.1, '4K, 24 min', to(2.4)),
  f('twin', 'Downloads', 'Concert (1).mp4', 8.1, '', { keep: '~/Videos/Concert.mp4' }), f('twin', 'Documents', 'Photo backup.zip', 6.3, '', { keep: '~/Pictures/Photo backup.zip' }),
  f('old', 'Downloads', 'Game installer.zip', 12.4, '7 months old'), f('old', 'Downloads', 'Map pack.zip', 3.9, '5 months old'),
  f('left', 'Games', 'Mods of a removed game', 7.5, 'The game is gone'), f('left', 'Apps', 'Browser cache', 4.2, 'Fills up again slowly'),
  f('blur', 'Photos', 'Beach at sunset', 1.1, '38 almost the same'), f('blur', 'Photos', 'Birthday', .8, '26 almost the same') ] };
const items = DATA.items.map((x, i) => {
  const path = `/made-up/${x.area}/${x.name}`, set = x.group === 'blur' ? [0, 1, 2, 3].map(k => ({ name: `${x.name} ${k + 1}.jpg`, path: `${path} ${k + 1}.jpg`, bytes: x.bytes / 3, thumb: true })) : [];
  const { keep, ...rest } = x;
  return { sure: true, estimate: null, ...rest, id: 'f' + i, path, set, keep: set.length ? [0] : [], kept: keep ? [{ name: x.name, path: keep, bytes: x.bytes, thumb: false }] : set.slice(0, 1), thumb: x.group === 'big' || x.group === 'blur' };
});
const bin = [], gone = new Set();
const APPS = [['Chats', 6.4], ['Maps', 3.1], ['Music', 2.2], ['Browser', 1.3]].map(([name, v]) => ({ name, package: `made.up.${name}`, bytes: v * G }));
let usage = false;
let used = Object.values(DATA.areas).reduce((a, b) => a + b, 0) * G, scanned = false, scanning = false, stopped = false, auto = true;
const binned = id => bin.some(b => b.of.id === id);
const view = () => ({ scanning, scannedAt: scanned ? Math.floor(Date.now() / 1000) : null, unscanned: 0, unreadable: 0, appsHidden: PHONE && Q.has('noapps') && !usage, apps: PHONE && (!Q.has('noapps') || usage) ? APPS : [], binBytes: bin.reduce((a, b) => a + b.of.bytes, 0),
  disk: { capacity: DATA.cap * G, used, free: DATA.cap * G - used, low: DATA.cap * G - used < DATA.cap * G * .1 },
  areas: Object.entries(DATA.areas).map(([area, v]) => ({ area, bytes: v * G - items.filter(x => x.area === area && (binned(x.id) || gone.has(x.id))).reduce((a, x) => a + x.bytes, 0) })),
  findings: KIND === 'empty' ? [] : items.filter(x => !binned(x.id) && !gone.has(x.id)).map(x => ({ ...x })),
  week: KIND === 'week-none' ? { status: 'notYet' } : { status: 'since', since: Date.now() / 1000 - 7 * 86400, areas: [{ area: 'Videos', bytes: 4.6 * G }, { area: 'Photos', bytes: 1.4 * G }], largestNew: { name: 'Beach walk.mp4', area: 'Videos', bytes: 4.6 * G } } });
const entry = b => ({ id: b.id, name: b.of.name, path: b.of.path, area: b.of.area, bytes: b.of.bytes, daysLeft: 30 });
const wait = ms => new Promise(r => setTimeout(r, ms)), say = (k, payload) => L[k]?.({ payload });
let n = 0, granted = KIND !== 'need';
function picture(seed) {
  const pal = [['#27425e', '#e08a5b'], ['#3a2c55', '#e06a78'], ['#1d4a52', '#d8b25a'], ['#4a2f2c', '#cf7f4a']][seed % 4];
  return 'data:image/svg+xml,' + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 44"><rect width="60" height="44" fill="${pal[0]}"/><circle cx="${14 + seed * 7 % 34}" cy="20" r="7" fill="${pal[1]}"/><path d="M0 30q15-12 30 0t30-2v20H0z" opacity=".4"/></svg>`);
}
const COMMANDS = {
  permission_check: () => ({ granted }), permission_request: () => { granted = true; setTimeout(() => document.dispatchEvent(new Event('visibilitychange')), 300); },
  state: view, apps_refresh: view,
  apps_request: () => { usage = true; setTimeout(() => document.dispatchEvent(new Event('visibilitychange')), 300); },
  scan_start() { scanning = true; stopped = false; (async () => {
    for (let i = 1; i <= 5; i++) { await wait(120); if (stopped) break; say('scan-progress', { stage: 'files', files: i * 4211, bytes: used * i / 5, done: 0, total: 0 }); }
    if (!stopped) { say('scan-progress', { stage: 'photos', files: 0, bytes: 0, done: 40, total: 90 }); await wait(150); }
    scanning = false; if (KIND === 'fail') return say('scan-failed', { message: 'The scan failed.' });
    scanned = !stopped; say(stopped ? 'scan-cancelled' : 'scan-done', view()); })(); },
  scan_cancel() { stopped = true; },
  async bin_findings({ ids }) { await wait(200); const added = ids.filter(id => !binned(id)).map(id => { const b = { id: 'b' + n++, of: items.find(x => x.id === id) }; bin.push(b); return entry(b); }); return { added, failed: [] }; },
  bin_list: () => bin.map(entry),
  bin_restore({ ids }) { ids.forEach(id => bin.splice(bin.findIndex(b => b.id === id), 1)); return { restored: ids, failed: [] }; },
  bin_empty({ ids }) { const es = ids.map(id => bin.splice(bin.findIndex(b => b.id === id), 1)[0]), freed = es.reduce((a, b) => a + b.of.bytes, 0); es.forEach(b => gone.add(b.of.id)); used -= freed; return { freed }; },
  choose_keepers({ id, keep }) { const x = items.find(i => i.id === id); x.keep = keep; x.kept = keep.map(i => x.set[i]); x.bytes = x.set.reduce((a, s, i) => a + (keep.includes(i) ? 0 : s.bytes), 0); return { ...x }; },
  thumbnail: ({ id, index = 0 }) => picture(+id.slice(1) + index),
  send_to_vidsize: ({ ids }) => ({ sent: ids.length, missing: false }),
  update_check: () => Q.has('update') ? { available: true, version: '0.1.1', notes: '' } : { available: false, version: '', notes: '' },
  update_install: () => ({ ok: true, message: 'Follow the installer to finish.' }),
  update_settings_get: () => ({ autoCheck: auto }), update_settings_set: ({ autoCheck }) => ({ autoCheck: (auto = autoCheck) }),
};
export const invoke = async (cmd, args = {}) => COMMANDS[cmd](args);
export const listen = async (event, fn) => { L[event] = fn; };
