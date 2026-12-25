// A plain test interface. Every name shown comes from the drive, so it is only
// ever set as text, never as HTML.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

const GROUPS = { big: 'Big videos', twin: 'Saved twice', old: 'Old downloads', left: 'App leftovers', blur: 'Blurry or alike' };
const SHOWN = 50; // rows per group until asked for more
const chosen = new Set();
const more = new Set();
const thumbs = new Map();
let view = null;
let binned = [];

const size = (n) => {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${n.toFixed(i && n < 10 ? 1 : 0)} ${units[i]}`;
};
const el = (tag, text, cls) => {
  const e = document.createElement(tag);
  if (text !== undefined) e.textContent = text;
  if (cls) e.className = cls;
  return e;
};
const say = (text) => { $('message').textContent = text; };

async function call(command, args) {
  try {
    return await invoke(command, args);
  } catch (e) {
    say(String(e));
    throw e;
  }
}

function image(id, list, index) {
  const img = el('img');
  img.alt = '';
  const key = `${id} ${list} ${index}`;
  if (!thumbs.has(key)) thumbs.set(key, invoke('thumbnail', { id, list, index }).catch(() => null));
  thumbs.get(key).then((url) => { if (url) img.src = url; });
  return img;
}

function row(f) {
  const div = el('div', undefined, 'row');
  const box = el('input');
  box.type = 'checkbox';
  box.checked = chosen.has(f.id);
  box.onchange = () => (box.checked ? chosen.add(f.id) : chosen.delete(f.id));
  div.append(box);
  if (f.thumb && !f.set.length) div.append(image(f.id, null, 0));
  const text = el('div', undefined, 'text');
  text.append(el('span', `${f.name} · ${size(f.bytes)}`));
  const about = f.estimate === null ? '' : ` · about ${size(f.bytes - f.estimate)} saved by shrinking`;
  text.append(el('small', `${f.note}${about}${f.sure ? '' : ' · look first'}`));
  text.append(el('small', f.path));
  for (const k of f.set.length ? [] : f.kept) text.append(el('small', `Stays: ${k.path}`));
  if (f.set.length) {
    const set = el('div', undefined, 'set');
    f.set.forEach((s, i) => {
      const b = el('button', undefined, f.keep.includes(i) ? 'kept' : '');
      b.title = s.path;
      b.append(s.thumb ? image(f.id, 'set', i) : el('span', s.name));
      // Tapping turns "stays" on and off; at least one always stays.
      b.onclick = async () => {
        const keep = f.keep.includes(i) ? f.keep.filter((k) => k !== i) : [...f.keep, i];
        await call('choose_keepers', { id: f.id, keep });
        await refresh();
      };
      set.append(b);
    });
    text.append(set);
  }
  div.append(text);
  return div;
}

function draw() {
  const d = view.disk;
  $('disk').textContent = `${size(d.free)} free of ${size(d.capacity)}${d.low ? ' · space is low' : ''}`;
  $('scan').hidden = view.scanning;
  $('cancel').hidden = !view.scanning;
  if (!view.scanning) $('status').textContent = view.scannedAt ? '' : 'Scan to see what takes up space.';
  const areas = view.areas.map((a) => `${a.area} ${size(a.bytes)}`);
  if (view.unscanned) areas.push(`System and the rest ${size(view.unscanned)}`);
  $('areas').textContent = areas.join(' · ');
  const list = $('findings');
  list.replaceChildren();
  for (const [group, title] of Object.entries(GROUPS)) {
    const found = view.findings.filter((f) => f.group === group);
    if (!found.length) continue;
    list.append(el('h2', `${title} (${found.length})`));
    const shown = more.has(group) ? found : found.slice(0, SHOWN);
    list.append(...shown.map(row));
    if (shown.length < found.length) {
      const b = el('button', `Show all ${found.length}`);
      b.onclick = () => { more.add(group); draw(); };
      list.append(b);
    }
  }
  if (view.scannedAt && !view.findings.length) list.append(el('p', 'Nothing to clean.'));
  $('actions').hidden = !view.findings.length;
}

async function drawBin() {
  binned = await call('bin_list');
  const box = $('bin');
  box.replaceChildren();
  for (const e of binned) {
    const div = el('div', undefined, 'row');
    const text = el('div', undefined, 'text');
    text.append(el('span', `${e.name} · ${size(e.bytes)}`), el('small', `${e.daysLeft} days left · ${e.path}`));
    const back = el('button', 'Put back');
    back.onclick = () => restore([e.id]);
    div.append(text, back);
    box.append(div);
  }
  if (!binned.length) box.append(el('p', 'The bin is empty.'));
  $('empty').hidden = !binned.length;
  $('empty').textContent = `Empty now (${size(binned.reduce((t, e) => t + e.bytes, 0))})`;
  delete $('empty').dataset.sure;
}

async function refresh() {
  view = await call('state');
  draw();
  await drawBin();
}

async function restore(ids) {
  const done = await call('bin_restore', { ids });
  say(done.failed.length ? done.failed[0].message : 'Put back.');
  await refresh();
}

const picked = () => view.findings.map((f) => f.id).filter((id) => chosen.has(id));

$('scan').onclick = async () => {
  say('');
  chosen.clear();
  thumbs.clear();
  $('scan').hidden = true;
  $('cancel').hidden = false;
  await call('scan_start');
};
$('cancel').onclick = () => call('scan_cancel');
$('all').onclick = () => {
  const all = picked().length === view.findings.length;
  chosen.clear();
  if (!all) view.findings.forEach((f) => chosen.add(f.id));
  draw();
};
$('toBin').onclick = async () => {
  if (!picked().length) return say('Choose something first.');
  const done = await call('bin_findings', { ids: picked() });
  chosen.clear();
  say(`Moved ${done.added.length} to the bin.${done.failed.length ? ` ${done.failed.length} left alone: ${done.failed[0].message}` : ''}`);
  await refresh();
};
$('send').onclick = async () => {
  if (!picked().length) return say('Choose a video first.');
  const done = await call('send_to_vidsize', { ids: picked() });
  say(done.missing ? 'Install VidSize, and open it once, first.' : `Sent ${done.sent} to VidSize.`);
};
// Asks once: the second press does it.
$('empty').onclick = async () => {
  const button = $('empty');
  if (!button.dataset.sure) {
    button.dataset.sure = '1';
    button.textContent = 'This cannot be undone. Press again';
    return;
  }
  const done = await call('bin_empty', { ids: binned.map((e) => e.id) }).finally(refresh);
  say(`${size(done.freed)} freed.`);
};

$('check').onclick = async () => {
  $('update').textContent = 'Checking…';
  $('install').hidden = true;
  try {
    const found = await invoke('update_check');
    $('update').textContent = found.available ? `Version ${found.version} is ready.\n${found.notes}` : `Up to date (${found.version}).`;
    $('install').hidden = !found.available;
  } catch (e) {
    $('update').textContent = String(e);
  }
};
$('install').onclick = async () => {
  $('update').textContent = 'Downloading…';
  const done = await call('update_install');
  $('update').textContent = done.message;
};
$('auto').onchange = () => call('update_settings_set', { autoCheck: $('auto').checked });

async function permitted() {
  const { granted } = await call('permission_check');
  $('permission').hidden = granted;
  $('app').hidden = !granted;
  if (granted) await refresh();
}
$('allow').onclick = () => call('permission_request');
// Back from Android's settings page.
document.addEventListener('visibilitychange', () => {
  if (!document.hidden && $('app').hidden) permitted();
});

async function start() {
  const on = (name, f) => listen(name, (e) => f(e.payload));
  const names = { files: 'Looking through your files', leftovers: 'Looking for leftovers', copies: 'Comparing copies', photos: 'Comparing photos' };
  await on('scan-progress', (p) => {
    const count = p.stage === 'files' ? `${p.files} files, ${size(p.bytes)}` : p.total ? `${p.done} of ${p.total}` : '';
    $('status').textContent = `${names[p.stage]}… ${count}`;
  });
  await on('scan-results', (v) => { view = v; draw(); });
  await on('scan-done', (v) => { view = v; draw(); });
  await on('scan-cancelled', (v) => { view = v; draw(); say('Stopped. The list is not complete.'); });
  await on('scan-failed', async (p) => { await refresh(); say(p.message); });
  await on('low-space', (p) => say(`Space is low: ${size(p.free)} free.`));
  await permitted();
  const settings = await call('update_settings_get');
  $('auto').checked = settings.autoCheck;
  if (settings.autoCheck) $('check').onclick();
}
start();
