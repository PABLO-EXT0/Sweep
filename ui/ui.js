window.scene = {};
/* Words, lists, panels and the screens around them. city.js gives `scene` its own answers. */
const $ = q => document.querySelector(q), esc = s => String(s).replace(/[&<>"']/g, c => '&#' + c.charCodeAt() + ';');
const size = v => v < .000001 ? '0 MB' : v < .001 ? Math.max(1, Math.round(v * 1e6)) + ' KB' : v < .01 ? +(v * 1000).toFixed(1) + ' MB' : v < .95 ? Math.round(v * 100) * 10 + ' MB' : (v < 100 ? +v.toFixed(1) : Math.round(v)) + ' GB';
const many = (n, one, more) => n === 1 ? one : n.toLocaleString('en') + ' ' + more;
const P = { bin: 'M5 7h14M10 4h4M7 7l1 13h8l1-13', x: 'M6 6l12 12M18 6L6 18', up: 'M4 17l6-6 4 4 6-8M15 7h5v5', pie: 'M12 3a9 9 0 1 0 9 9h-9zM16 3.500A9 9 0 0 1 20.500 8H16z', back: 'M9 6l-5 5 5 5M4 11h10a5 5 0 0 1 0 10h-3', tick: 'M5 12.500l4.500 4.500L19 7.500', file: 'M7 3h7l4 4v14H7zM14 3v4h4', gear: 'M4 7h10M18 7h2M4 17h2M10 17h10M16 4.500v5M8 14.500v5' };
const icon = k => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${P[k]}"/></svg>`;
document.body.insertAdjacentHTML('beforeend', `<div id="hud"><div id="state"><h1></h1><p></p></div><button type="button" id="b-set" aria-label="Settings">${icon('gear')}</button><nav id="chips" aria-label="What can go"></nav><div id="acts"><button type="button" id="b-inside">${icon('pie')}<span>What's inside</span></button><button type="button" id="b-grew">${icon('up')}<span>This week</span></button><button type="button" id="b-bin">${icon('bin')}<span>Bin</span></button></div></div><section id="panel" aria-live="polite" tabindex="-1"></section><div id="toast" role="status"></div><button type="button" id="note"><b></b><span></span></button><div id="cover" role="status"></div>`);

let view = null, ticks = new Set(), busy = false, update = null, auto = null, doomed = [];
const open = (k, v) => {
  if (!view) history.pushState({ panel: 1 }, ''); // so the phone's back closes the panel
  view = { k, v }; ticks = new Set(k === 'group' ? core.here(v).filter(x => x.sure).map(x => x.id) : []);
  draw(); $('#panel').scrollTop = 0; document.body.dataset.open = k; scene.focus?.(k === 'group' ? v : null, k === 'item' ? v : null); if (k === 'grew') scene.grew?.();
};
const shut = () => { view = null; delete document.body.dataset.open; $('#panel').innerHTML = ''; scene.focus?.(null, null); };
const close = () => { if (!view) return; shut(); if (history.state?.panel) history.back(); };
addEventListener('popstate', shut);

/* real pictures, asked for only when a row comes into sight */
const thumbs = new Map(), getThumb = (id, list, index) => { const k = `${id} ${list} ${index}`; if (!thumbs.has(k)) thumbs.set(k, core.invoke('thumbnail', { id, list, index }).catch(() => null)); return thumbs.get(k); };
const image = src => { const i = new Image(); i.className = 'pic'; i.alt = ''; i.src = src; return i; };
async function show(e) { // a placeholder stays where there is no picture
  const d = e.dataset, src = await getThumb(d.thumb, d.list, d.index === undefined ? undefined : +d.index);
  if (src?.startsWith('data:image/') && e.isConnected) e.replaceWith(image(src));
}
const seen = new IntersectionObserver(es => es.forEach(e => { if (e.isIntersecting) { seen.unobserve(e.target); show(e.target); } }));
const hold = (id, list, index) => `<span class="pic" data-thumb="${esc(id)}"${list ? ` data-list="${list}" data-index="${index}"` : ''}>${icon('file')}</span>`;
const pictureOf = x => x.set.length ? (x.set[x.keep[0]]?.thumb ? hold(x.id, 'set', x.keep[0]) : '') : x.thumb ? hold(x.id) : '';
/* every photo of a set, so nothing is judged blind: tap to choose what stays */
const strip = x => x.set.length ? `<p>Tap a photo to keep it too, or to let it go.</p><div class="strip">${x.set.map((s, i) => `<button type="button" data-pick="${i}" class="${x.keep.includes(i) ? 'keep' : ''}" aria-pressed="${x.keep.includes(i)}" aria-label="${esc(s.name)}">${hold(x.id, 'set', i)}</button>`).join('')}</div>` : x.thumb ? `<div class="strip one"><span>${hold(x.id)}</span></div>` : '';
const note = x => esc(x.note) + (x.g === 'twin' && x.kept[0] ? `${x.note ? '. ' : ''}Stays: ${esc(x.kept[0].path)}` : '') + (x.sure ? '' : `${x.note ? '. ' : ''}Look first`);
const row = x => `<li><label><input type="checkbox" data-t="${esc(x.id)}" ${ticks.has(x.id) ? 'checked' : ''}><i>${icon('tick')}</i>${pictureOf(x)}<span><b>${esc(x.n)}</b><small>${note(x)}</small></span><em>${size(x.gb)}${x.to ? `<small>to about ${size(x.to)}</small>` : ''}</em></label></li>`;
const head = (t, c) => `<header${c ? ` data-c="${c}"` : ''}><h2>${t}</h2><button type="button" data-a="close" aria-label="Close">${icon('x')}</button></header>`;
const acts = xs => {
  const vids = xs.filter(x => x.to);
  return (vids.length ? `<button type="button" class="b1" data-a="shrink">Shrink with VidSize<small>saves about ${size(core.gain(vids))}</small></button>` : '') + `<button type="button" class="${vids.length ? 'b2' : 'b1'}" data-a="bin" ${xs.length && !busy ? '' : 'disabled'}>Move${xs.length > 1 ? ' ' + xs.length : ''} to bin${xs.length ? `<small>${size(core.sum(xs))}</small>` : ''}</button>`;
};
const chosen = () => view?.k === 'item' ? [view.v].filter(x => x.at === 'here') : core.S.items.filter(x => ticks.has(x.id) && x.at === 'here');
const bars = (o, plus) => { const m = Math.max(...o.map(r => r[1]), 1e-9); return `<ul class="bars">${o.map(([n, v, sub]) => `<li><b>${esc(n)}</b><em>${plus}${size(v)}</em><u data-w="${v / m * 100}"></u>${sub ? `<small>${esc(sub)}</small>` : ''}</li>`).join('')}</ul>`; };
const dress = p => { // colours and widths are set from here, so the page needs no inline styles
  p.querySelectorAll('[data-c]').forEach(e => e.style.setProperty('--c', e.dataset.c));
  p.querySelectorAll('[data-w]').forEach(e => e.style.setProperty('--w', e.dataset.w + '%'));
};
function draw() {
  const p = $('#panel'); if (!view) return; const { k, v } = view; let h = '';
  if (k === 'group') { const xs = core.here(v); h = head(G[v].n, G[v].c) + (xs.length ? `<p>${G[v].why}</p>${xs.length > 1 ? '<div class="tools"><button type="button" data-a="all">Select all</button><button type="button" data-a="none">Select none</button></div>' : ''}<ul class="rows">${xs.map(row).join('')}</ul><footer>${acts(chosen())}</footer>` : `<p class="big">Nothing to clean here.</p>`); }
  else if (k === 'item') h = head(esc(v.n), G[v.g].c) + `<p><b class="gb">${size(v.gb)}</b>${note(v)}</p><p class="path">${esc(v.path)}</p>${strip(v)}<footer>${acts(chosen())}</footer>`;
  else if (k === 'bin') { const b = core.bin; h = head('Bin') + (b.length ? `<p>These still take up <b>${size(core.binGb())}</b>. Each one is deleted after 30 days, or empty the bin and get the space now.</p><ul class="rows">${b.map((e, i) => `<li class="binned"><span><b>${esc(e.n)}</b><small>${many(e.days, '1 day', 'days')} left</small></span><em>${size(e.gb)}</em><button type="button" data-back="${i}" aria-label="Put back ${esc(e.n)}">${icon('back')}</button></li>`).join('')}</ul><footer><button type="button" class="b1" data-a="empty">Empty now<small>frees ${size(core.binGb())}</small></button><button type="button" class="b2" data-a="allback">Put everything back</button></footer>` : '<p class="big">The bin is empty.</p>'); }
  else if (k === 'sure') h = head('Empty the bin?') + `<p>${doomed.length === 1 ? 'This file is' : `These ${doomed.length} files are`} deleted for good. This can't be undone.</p><footer><button type="button" class="b1" data-a="really">Delete for good<small>frees ${size(core.sum(core.bin.filter(e => doomed.includes(e.id))))}</small></button><button type="button" class="b2" data-a="tobin">Not yet</button></footer>`;
  else if (k === 'inside') h = head("What's inside") + bars(Object.entries(core.S.areas).sort((a, b) => b[1] - a[1]).concat(core.bin.length ? [['Bin', core.binGb()]] : []), '') + (core.S.appsHidden ? '<footer><button type="button" class="b1" data-a="appsizes">Show app sizes<small>needs usage access</small></button></footer>' : core.S.apps.length ? '<p><b>Biggest apps</b></p>' + bars(core.S.apps.slice(0, 15), '') : '') + (core.S.unreadable ? `<p>${many(core.S.unreadable, '1 folder or file', 'folders and files')} couldn't be read, so ${core.S.unreadable === 1 ? 'it is' : 'they are'} not counted.</p>` : '');
  else if (k === 'grew') { const w = core.S.week; h = head('What grew this week');
    if (w?.status !== 'since') h += '<p class="big">Comes back next week. Sweep needs a week of sizes to compare.</p>';
    else if (!w.areas.length) h += '<p class="big">Nothing grew.</p>';
    else { const big = w.largestNew; h += `<p><b class="gb">+${size(core.sum(w.areas, a => a.bytes / GB))}</b>since ${new Date(w.since * 1000).toLocaleDateString('en', { weekday: 'long', day: 'numeric', month: 'short' })}</p>` + bars(w.areas.map(a => [a.area, a.bytes / GB, big && big.area === a.area ? `Biggest new one: ${big.name}, ${size(big.bytes / GB)}` : '']), '+'); } }
  else if (k === 'set') h = head('Settings') + `<p>${update ? `Version ${esc(update.version)} is ready.` : 'Sweep cleans only when you say so.'}</p>${auto === null ? '' : `<ul class="rows"><li><label><input type="checkbox" data-auto ${auto ? 'checked' : ''}><i>${icon('tick')}</i><span><b>Check for updates when Sweep opens</b></span></label></li></ul>`}<footer>${update ? `<button type="button" class="b1" data-a="install" ${busy ? 'disabled' : ''}>Update Sweep</button>` : '<button type="button" class="b2" data-a="look">Check for an update</button>'}<button type="button" class="b2" data-a="rescan">Scan again</button></footer>`;
  p.innerHTML = h; dress(p);
  p.querySelectorAll('[data-thumb]').forEach(e => seen.observe(e));
}
function words() {
  $('#hud').style.visibility = core.ready() ? '' : 'hidden'; if (!core.ready()) return;
  const f = core.free(), b = core.binGb(), c = core.could(); $('#state h1').textContent = `${f > 10 ? Math.round(f) + ' GB' : size(Math.max(0, f))} free`;
  $('#state p').textContent = core.S.partial ? 'Not fully scanned. Scan again in Settings' : b ? `${size(b)} more when you empty the bin` : c > .001 ? `of ${Math.round(core.S.cap)} GB. You can win back ${size(c)}` : `of ${Math.round(core.S.cap)} GB. All tidy`;
  $('#chips').innerHTML = Object.entries(G).map(([k, g]) => { const xs = core.here(k); return `<button type="button" data-g="${k}" data-c="${g.c}" data-d="${g.d}" ${xs.length ? '' : 'class="none"'}><b>${g.n}</b><span>${xs.length ? size(core.sum(xs)) : 'Clean'}</span></button>`; }).join('');
  $('#chips').querySelectorAll('button').forEach(e => { e.style.setProperty('--c', e.dataset.c); e.style.setProperty('--d', e.dataset.d); });
  $('#b-bin span').textContent = b ? size(b) : 'Bin'; $('#b-bin').classList.toggle('full', b > 0);
}
let tt; function toast(t, undo, hold) { const e = $('#toast'); e.innerHTML = `<span>${esc(t)}</span>` + (undo ? '<button type="button">Undo</button>' : ''); e.classList.add('up'); clearTimeout(tt); if (!hold) tt = setTimeout(() => e.classList.remove('up'), 5200); if (undo) e.querySelector('button').onclick = () => { e.classList.remove('up'); undo(); }; }
/* one change at a time, and say so when it goes wrong */
async function run(job) {
  if (busy || core.scanning()) return toast('One moment, still working');
  busy = true;
  try { await job(); } catch (e) { toast(String(e?.message || e)); } finally { busy = false; draw(); }
}
const missed = r => r.failed.length ? `${many(r.failed.length, '1 was', 'were')} left alone. ${r.failed[0].message}` : '';
const putBack = ids => run(async () => { const r = await core.restore(ids); toast(missed(r) || 'Put back'); });
const toBin = xs => run(async () => {
  if (!xs.length) return; close(); toast('Moving to the bin', null, true);
  const r = await core.clean(xs), what = many(r.done.length, xs.find(x => x.id === r.done[0])?.n, 'things');
  if (!r.done.length) return toast(missed(r) || 'Nothing was moved');
  toast(`${what} moved to the bin${r.failed.length ? '. ' + missed(r) : ''}`, r.entries.length ? () => putBack(r.entries) : null);
});
const look = async () => {
  try { const u = await core.invoke('update_check'); core.say('update', u.available ? u : null); toast(u.available ? `Version ${u.version} is ready` : 'You have the latest Sweep'); }
  catch (e) { toast(String(e)); }
};
const A = {
  close, bin: () => toBin(chosen()),
  all() { ticks = new Set(core.here(view.v).map(x => x.id)); draw(); }, none() { ticks.clear(); draw(); },
  shrink() { const xs = chosen().filter(x => x.to); run(async () => { const r = await core.invoke('send_to_vidsize', { ids: xs.map(x => x.id) }); if (r.missing) return toast("VidSize isn't installed. Get it in Orbit, then try again"); close(); toast(`${many(r.sent, '1 video', 'videos')} sent to VidSize. The original stays until you bin it`); }); },
  empty: () => { doomed = core.bin.map(e => e.id); open('sure'); }, tobin: () => open('bin'),
  allback: () => { close(); putBack(core.bin.map(e => e.id)); },
  really: () => { const ids = doomed; close(); run(async () => { toast('Emptying the bin', null, true); const r = await core.empty(ids); toast(`${size(r.freed)} freed`); }); },
  rescan: () => { if (busy) return toast('One moment, still working'); close(); core.scan(); },
  appsizes: () => core.invoke('apps_request').catch(e => toast(String(e))),
  look, install: () => run(async () => { toast('Getting the update', null, true); const r = await core.invoke('update_install'); toast(r.message); }),
};
$('#panel').addEventListener('click', e => { const b = e.target.closest('button'); if (!b) return; if (b.dataset.pick !== undefined) {
  const x = view.v, i = +b.dataset.pick, keep = x.keep.includes(i) ? x.keep.filter(k => k !== i) : [...x.keep, i];
  if (!keep.length) return toast('At least one photo stays'); run(() => core.choose(x, keep)); } else if (b.dataset.back) { const x = core.bin[+b.dataset.back]; if (x) putBack([x.id]); } else A[b.dataset.a]?.(); });
$('#panel').addEventListener('change', e => { if (e.target.dataset.auto !== undefined) return run(async () => { auto = (await core.invoke('update_settings_set', { autoCheck: e.target.checked })).autoCheck; }); const t = e.target.dataset.t; if (t === undefined) return; e.target.checked ? ticks.add(t) : ticks.delete(t); $('#panel footer').innerHTML = acts(chosen()); });
$('#chips').onclick = e => { const b = e.target.closest('button'); if (b) view?.k === 'group' && view.v === b.dataset.g ? close() : open('group', b.dataset.g); };
for (const k of ['inside', 'grew', 'bin']) $('#b-' + k).onclick = () => view?.k === k ? close() : open(k);
$('#b-set').onclick = async () => { if (view?.k === 'set') return close(); open('set'); try { auto = (await core.invoke('update_settings_get')).autoCheck; if (view?.k === 'set') draw(); } catch (e) { toast(String(e)); } };
addEventListener('keydown', e => { if (e.key === 'Escape') close(); });

/* the screens before there is anything to show */
const COVER = $('#cover');
function cover(title, text, button, act) {
  delete COVER.dataset.s; COVER.hidden = false;
  COVER.innerHTML = `<div class="crane" aria-hidden="true"><i></i><i></i><i></i><i></i></div><h2>${title}</h2><p>${esc(text)}</p>` + (button ? `<button type="button">${button}</button>` : '');
  if (button) COVER.querySelector('button').onclick = act;
}
core.on('need', () => cover('Sweep needs to see your files', 'To find what fills the phone, Android has to allow access to all files. Nothing leaves the phone.', 'Allow access', () => core.invoke('permission_request').catch(e => toast(String(e)))));
let asking = false; // coming back from Android's settings
document.addEventListener('visibilitychange', async () => { if (!document.hidden && core.ready() && core.S.appsHidden) return core.measureApps().catch(e => toast(String(e))); if (document.hidden || core.ready() || core.scanning() || asking || !COVER.querySelector('button')) return; asking = true; try { await core.check(); } finally { asking = false; } });
const STAGES = { leftovers: 'Looking for leftovers', copies: 'Comparing copies', photos: 'Looking at photos' };
core.on('progress', p => {
  const t = !p ? 'Looking at your files' : p.stage === 'files' ? `${p.files.toLocaleString('en')} files, ${size(p.bytes / GB)} so far` : STAGES[p.stage] + (p.total ? `, ${p.done.toLocaleString('en')} of ${p.total.toLocaleString('en')}` : '');
  if (!COVER.hidden && COVER.dataset.s === 'scan') { COVER.querySelector('p').textContent = t; return; }
  close(); cover('Surveying the city', t, 'Stop', () => core.invoke('scan_cancel').catch(e => toast(String(e)))); COVER.dataset.s = 'scan';
});
core.on('failed', m => { cover("That didn't work", m, 'Try again', () => location.reload()); });
core.on('reset', () => {
  COVER.hidden = true; delete COVER.dataset.s; thumbs.clear(); shut();
  if (core.S.low) { const N = $('#note'); N.children[0].textContent = `Only ${size(core.free())} left on this ${DEV}`; N.children[1].textContent = core.could() > .001 ? `Tap to win back up to ${size(core.could())}` : 'Nothing safe to remove was found'; N.classList.add('up'); setTimeout(() => N.classList.remove('up'), 7000); }
});
$('#note').onclick = () => { $('#note').classList.remove('up'); open('group', Object.keys(G).sort((a, b) => core.sum(core.here(b)) - core.sum(core.here(a)))[0]); };
core.on('update', u => { update = u; $('#b-set').classList.toggle('new', !!u); if (view?.k === 'set') draw(); });
core.on('any', words); words(); cover('Sweep', 'Opening');
