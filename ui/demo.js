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
const items = DATA.items.map((x, i) => ({ ...x, id: 'f' + i }));
const bin = [], gone = new Set();
let used = Object.values(DATA.areas).reduce((a, b) => a + b, 0) * G;
const binned = id => bin.some(b => b.of.id === id);
const state = () => ({ platform: PHONE ? 'android' : 'linux', capacity: DATA.cap * G, used, free: DATA.cap * G - used,
  areas: Object.entries(DATA.areas).map(([name, v]) => ({ name, bytes: v * G - items.filter(x => x.area === name && (binned(x.id) || gone.has(x.id))).reduce((a, x) => a + x.bytes, 0) })),
  findings: KIND === 'empty' ? [] : items.filter(x => !binned(x.id) && !gone.has(x.id)),
  bin: bin.map(b => ({ id: b.id, name: b.of.name, bytes: b.of.bytes, days_left: 30 })),
  week: KIND === 'week-none' ? null : { since: Date.now() / 1000 - 6 * 86400, areas: [{ name: 'Videos', grew: 4.6 * G, note: 'Mostly Beach walk.mp4' }, { name: 'Photos', grew: 1.4 * G, note: '' }] } });
const wait = ms => new Promise(r => setTimeout(r, ms)), say = (k, payload) => L[k]?.({ payload });
let n = 0, granted = KIND !== 'need', scanned = false;
function picture(seed) {
  const pal = [['#27425e', '#e08a5b'], ['#3a2c55', '#e06a78'], ['#1d4a52', '#d8b25a'], ['#4a2f2c', '#cf7f4a']][seed % 4];
  return 'data:image/svg+xml,' + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 44"><rect width="60" height="44" fill="${pal[0]}"/><circle cx="${14 + seed * 7 % 34}" cy="20" r="7" fill="${pal[1]}"/><path d="M0 30q15-12 30 0t30-2v20H0z" opacity=".4"/></svg>`);
}
const COMMANDS = {
  permission: () => ({ granted }), request_permission: () => { granted = true; setTimeout(() => document.dispatchEvent(new Event('visibilitychange')), 300); },
  get_state: () => scanned ? state() : null,
  async start_scan() { (async () => { for (let i = 1; i <= 5; i++) { await wait(120); say('scan-progress', { files: i * 4211, bytes: used * i / 5 }); } if (KIND === 'fail') return say('scan-failed', { message: 'The drive could not be read.' }); scanned = true; say('scan-done', state()); })(); },
  async clean({ ids }) { await wait(200); const done = ids.filter(id => !binned(id)); done.forEach(id => bin.push({ id: 'b' + n++, of: items.find(x => x.id === id) })); return { done, failed: [], freed: 0, state: state() }; },
  bin_restore({ ids }) { ids.forEach(id => bin.splice(bin.findIndex(b => b.id === id), 1)); return { done: ids, failed: [], freed: 0, state: state() }; },
  bin_empty() { const es = bin.splice(0), freed = es.reduce((a, b) => a + b.of.bytes, 0); es.forEach(b => gone.add(b.of.id)); used -= freed; return { done: es.map(b => b.id), failed: [], freed, state: state() }; },
  thumbnails: ({ id }) => { const x = items.find(i => i.id === id), k = +id.slice(1); return x.group === 'blur' ? [0, 1, 2, 3].map(i => ({ src: picture(k + i), keep: i === 0 })) : [{ src: picture(k), keep: false }]; },
  send_to_vidsize: ({ ids }) => ({ sent: ids.length }),
  check_update: () => Q.has('update') ? { version: '0.1.1' } : null, install_update: async () => { for (let p = 0; p <= 100; p += 25) { await wait(150); say('update-progress', { percent: p }); } },
};
export const invoke = async (cmd, args = {}) => COMMANDS[cmd](args);
export const listen = async (event, fn) => { L[event] = fn; };
