import * as T from './vendor/three.module.min.js';
/* The island is the whole drive seen from above: every block takes its true share of the ground, and the park is what is free. */
const { S } = core, cv = $('#scene'), wide = () => innerWidth >= 760;
let W, IW, ID, root, world = null, view3 = { g: null, i: null };
let sd = 7; const rnd = () => (sd = (sd * 16807) % 2147483647) / 2147483647, clamp = (x, a, b) => Math.min(b, Math.max(a, x)), ez = (a, b, k, dt) => a + (b - a) * (1 - Math.exp(-k * dt));
function squarify(list, x, y, w, h) { // [{v,...}] -> adds x,y,w,h
  list = [...list].sort((a, b) => b.v - a.v); const tot = list.reduce((t, r) => t + r.v, 0), k = w * h / tot; list.forEach(r => { r.a = r.v * k; });
  while (list.length) { const s = Math.min(w, h); let n = 1, best = 1e9; for (let i = 1; i <= list.length; i++) { const p = list.slice(0, i), A = p.reduce((t, r) => t + r.a, 0), wst = Math.max(...p.map(r => Math.max(s * s * r.a / (A * A), A * A / (s * s * r.a)))); if (wst <= best) { best = wst; n = i; } else break; }
    const p = list.splice(0, n), A = p.reduce((t, r) => t + r.a, 0), th = A / s; let o = 0; for (const r of p) { const l = r.a / th; if (w >= h) Object.assign(r, { x, y: y + o, w: th, h: l }); else Object.assign(r, { x: x + o, y, w: l, h: th }); o += l; } if (w >= h) { x += th; w -= th; } else { y += th; h -= th; } }
}
const R = new T.WebGLRenderer({ canvas: cv, antialias: true, powerPreference: 'high-performance' }); R.setPixelRatio(Math.min(devicePixelRatio, 1.75)); R.shadowMap.enabled = true; R.shadowMap.type = T.PCFShadowMap;
const sc = new T.Scene(), cam = new T.PerspectiveCamera(24, 1, 1, 300); sc.background = new T.Color('#190e15');
sc.add(new T.HemisphereLight('#ffd9cf', '#3a1f33', 1.25)); const sun = new T.DirectionalLight('#ffc09a', 2.5); sun.position.set(-12, 15, 9); sun.castShadow = true; sun.shadow.mapSize.set(2048, 2048); Object.assign(sun.shadow.camera, { left: -15, right: 15, top: 15, bottom: -15, near: 1, far: 50 }); sun.shadow.bias = -.0008; sun.shadow.normalBias = .03; sc.add(sun);
const mat = (c, o) => new T.MeshStandardMaterial({ color: c, roughness: .8, ...o }), BOX = new T.BoxGeometry(1, 1, 1); BOX.translate(0, .5, 0);
const WIN = new T.PlaneGeometry(.13, .17), SPH = new T.SphereGeometry(1, 24, 18), SHARED = new Set([BOX, WIN, SPH]);
const box = (m, w, h, d, x, y, z, par = root) => { const k = new T.Mesh(BOX, m); k.scale.set(w, h, d); k.position.set(x, y, z); k.castShadow = k.receiveShadow = true; par.add(k); return k; };
function make() { // one city for one scan
sd = 7; W = wide(); IW = W ? 17 : 10.6; ID = W ? 11.4 : 13.6; root = new T.Group(); sc.add(root);
box(mat('#3a2230'), IW + 1.5, 1.1, ID + 1.5, 0, -1.22, 0); box(mat('#4b2c3c'), IW + 1.5, .12, ID + 1.5, 0, -.12, 0);
/* blocks */
const areas = { ...S.areas }, loose = S.used - core.sum(Object.values(areas), v => v); if (loose > S.cap * .02) areas.Other = (areas.Other || 0) + loose;
const drawn = new Set(core.here().slice(0, 24)); for (const g in G) core.here(g).slice(0, 3).forEach(x => drawn.add(x)); // the biggest get a tower, the lists have them all
for (const x of drawn) if (!(areas[x.area] > 0)) areas[x.area] = x.gb;
const blocks = Object.keys(areas).filter(n => areas[n] > 0).map(n => ({ n, v: Math.max(areas[n], S.cap * .012) })); blocks.push({ n: 'Free', free: true, v: Math.max(core.free(), S.cap * .05) }); squarify(blocks, -IW / 2, -ID / 2, IW, ID);
const lowT = [], wins = [], trees = [], sites = [], GAP = .2, pave = mat('#2a1722'), grass = mat('#2f6b46', { roughness: 1 }), dirt = mat('#6b4a44', { roughness: 1 });
function windows(list, w, h, d, x, z, lit) { const step = .3; for (const [nx, nz, len] of [[0, 1, w], [1, 0, d], [-1, 0, d], [0, -1, w]]) { const n = Math.floor((len - .14) / step), m = Math.floor((h - .12) / .32); for (let i = 0; i < n; i++) for (let j = 0; j < m; j++) if (rnd() < lit) { const o = (i - (n - 1) / 2) * step; list.push([x + (nx ? nx * (w / 2 + .006) : o), .24 + j * .32, z + (nz ? nz * (d / 2 + .006) : o), Math.atan2(nx, nz)]); } } }
const TREE = (x, z, s, at) => trees.push({ x, z, s, k: at ? 0 : 1, go: !at });
const plant = (r, at) => { const n = Math.max(2, Math.round(r.w * r.h * 1.5)); for (let i = 0; i < n; i++) TREE(r.x + .25 + rnd() * Math.max(.02, r.w - .5), r.y + .25 + rnd() * Math.max(.02, r.h - .5), .6 + rnd() * .6, at); };
for (const b of blocks) { const x = b.x + GAP / 2, y = b.y + GAP / 2, w = b.w - GAP, h = b.h - GAP; const free = b.free; box(free ? grass : pave, w, .09, h, x + w / 2, 0, y + h / 2); if (free) { plant({ x, y, w, h }); continue; }
  const its = [...drawn].filter(i => i.area === b.n).map(i => ({ it: i, v: Math.max(i.gb, S.cap * .0065) })), all = [...its]; const r0 = b.v - core.sum(its, q => q.v); if (r0 > 0) all.push({ v: Math.max(r0, b.v * .1) }); squarify(all, x + .05, y + .05, w - .1, h - .1);
  for (const r of all) if (r.it) sites.push(r); else { const nx = Math.max(1, Math.round(r.w / .95)), nz = Math.max(1, Math.round(r.h / .95)), cw = r.w / nx, cd = r.h / nz; for (let i = 0; i < nx; i++) for (let j = 0; j < nz; j++) { const W2 = cw - .16, D2 = cd - .16, H = .35 + rnd() * rnd() * 1.5, X = r.x + (i + .5) * cw, Z = r.y + (j + .5) * cd; lowT.push([X, Z, W2, H, D2]); windows(wins, W2, H, D2, X, Z, .3); } } }
const O = new T.Object3D(), inst = (g, m, n) => { const k = new T.InstancedMesh(g, m, Math.max(1, n)); k.castShadow = k.receiveShadow = true; k.frustumCulled = false; root.add(k); return k; };
const lowM = mat('#6a4457'), low = inst(BOX, lowM, lowT.length), tint = new T.Color(); lowT.forEach(([x, z, w, h, d], i) => { O.position.set(x, .09, z); O.rotation.y = 0; O.scale.set(w, h, d); O.updateMatrix(); low.setMatrixAt(i, O.matrix); low.setColorAt(i, tint.setHSL(0, 0, .62 + rnd() * .38)); });
const winM = new T.MeshBasicMaterial({ color: '#f4b878' }), putW = (mesh, l) => { l.forEach(([x, y, z, r], i) => { O.position.set(x, y, z); O.rotation.y = r; O.scale.setScalar(1); O.updateMatrix(); mesh.setMatrixAt(i, O.matrix); }); mesh.castShadow = mesh.receiveShadow = false; }; const lw = inst(WIN, winM, wins.length); putW(lw, wins.map(q => [q[0], q[1] + .06, q[2], q[3]]));
/* one tower for every file that could go */
const hOf = v => .75 + Math.sqrt(v / S.cap) * 17, winL = new T.MeshBasicMaterial({ color: '#fff0c8' });
for (const s of sites) { const c = G[s.it.g].c, w = s.w - .14, d = s.h - .14, H = hOf(s.it.gb), g = new T.Group(); g.position.set(s.x + s.w / 2, .09, s.y + s.h / 2); root.add(g); s.m = mat(c, { roughness: .6 }); s.m2 = mat(G[s.it.g].d, { roughness: .7 }); s.wm = winL.clone(); s.top = Math.min(w, d) > .7 ? .3 : 0; const H1 = H - s.top; box(s.m, w, H1, d, 0, 0, 0, g); if (s.top) box(s.m2, w * .6, s.top, d * .6, 0, H1, 0, g); if (H > 2.4) box(s.m2, .06, .7, .06, w * .15, H, 0, g); const l = []; windows(l, w, H1, d, 0, 0, .72); const iw = new T.InstancedMesh(WIN, s.wm, Math.max(1, l.length)); putW(iw, l); iw.count = l.length; g.add(iw); Object.assign(s, { g, w0: w, d0: d, H, k: 1, vk: 0, want: 1, tilt: 0, dim: 0, X: g.position.x, Z: g.position.z }); g.traverse(o => { o.userData.s = s; });
  s.pile = new T.Group(); s.pile.position.copy(g.position); s.pile.visible = false; root.add(s.pile); box(dirt, w, .05, d, 0, 0, 0, s.pile); const nb = clamp(Math.round(w * d * 5), 4, 16); for (let i = 0; i < nb; i++) { const q = .14 + rnd() * .2, b = box(rnd() < .5 ? s.m2 : s.m, q, q * .8, q * 1.2, (rnd() - .5) * (w - .2), .04, (rnd() - .5) * (d - .2), s.pile); b.rotation.set(rnd() * .5, rnd() * 3, rnd() * .5); }
  s.lawn = box(grass, s.w, .05, s.h, s.X, .09, s.Z); s.lawn.visible = false; s.lawn.castShadow = false; }
const byId = new Map(sites.map(s => [s.it, s]));
/* trees, with room for every plot */
const TM = 420, tr = inst(new T.ConeGeometry(.26, .78, 9).translate(0, .52, 0), mat('#48935d', { roughness: 1 }), TM), tk = inst(new T.CylinderGeometry(.045, .06, .2, 6).translate(0, .1, 0), mat('#7a5142'), TM);
let treesDirty = true; function drawTrees(dt) { let mov = treesDirty; for (const t of trees) if (t.go && t.k < 1) { t.k = Math.min(1, t.k + dt * 1.6); mov = true; } if (!mov) return; treesDirty = false; const n = Math.min(TM, trees.length); for (let i = 0; i < n; i++) { const t = trees[i], e = t.k < 1 ? 1 + 2.4 * (t.k - 1) ** 3 + 1.4 * (t.k - 1) ** 2 : 1; O.position.set(t.x, .11, t.z); O.rotation.y = i; O.scale.setScalar(Math.max(.001, t.s * e)); O.updateMatrix(); tr.setMatrixAt(i, O.matrix); tk.setMatrixAt(i, O.matrix); } tr.count = tk.count = n; tr.instanceMatrix.needsUpdate = tk.instanceMatrix.needsUpdate = true; }
/* the skip: what you knock down waits here */
const skip = new T.Group(), sm = mat('#e0b13a', { roughness: .5 }), SZ = ID / 2 + 2.0; root.add(skip); skip.position.set(0, -1.2, SZ); { box(sm, 3.4, .14, 1.5, 0, 0, 0, skip); for (const z of [-.75, .75]) box(sm, 3.4, 1.0, .12, 0, 0, z, skip); for (const x of [-1.7, 1.7]) box(sm, .12, 1.0, 1.6, x, 0, 0, skip); for (let i = -1; i < 2; i++) box(mat('#a97f1f'), .14, 1.04, .06, i * 1.05, 0, .82, skip); } const pad = box(mat('#3a2230'), 5.2, .5, 2.6, 0, -1.72, SZ); pad.castShadow = false; skip.traverse(o => { o.userData.skip = 1; });
const heap = []; for (let i = 0; i < 46; i++) { const s = .2 + rnd() * .22, k = box(mat('#fff'), s, s, s * 1.2, (rnd() - .5) * 2.9, .14 + (i / 46) * .95, (rnd() - .5) * 1.05, skip); k.rotation.set(rnd() * 3, rnd() * 3, rnd()); k.visible = false; heap.push(k); } let filled = 0;
function fill() { const n = core.bin.length ? clamp(Math.round(5 + core.binGb() / S.cap * 330), 5, 46) : 0; for (let i = 0; i < 46; i++) { heap[i].visible = i < n; if (i < n) { const e = core.bin[i % core.bin.length]; heap[i].material.color.set(G[e.x?.g || 'old'].c).multiplyScalar(.8); } } filled = n; }
/* wrecking balls, bits and dust */
const balls = [], bits = [], BM = mat('#9aa0ad', { metalness: .5, roughness: .35 }), PUF = new T.MeshBasicMaterial({ color: '#d7b3a4', transparent: true, opacity: .5 });
function wreck(s, wait) { const g = new T.Group(), L = 15, r = clamp(Math.min(s.w0, s.d0) * .5, .35, .85), b = new T.Mesh(SPH, BM); b.scale.setScalar(r); b.position.y = -L; b.castShadow = true; g.add(b); const c = box(BM, .07, L, .07, 0, -L, 0, g); c.castShadow = false; g.position.set(s.X, L + s.H * .55, s.Z); g.rotation.y = .5; g.visible = false; const q = new T.Group(); q.add(...g.children); g.add(q); root.add(g); balls.push({ g, q, s, t: -wait, hit: false }); }
function burst(s, toSkip) { const n = clamp(Math.round(s.H * s.w0 * 7), 8, 34); for (let i = 0; i < n; i++) { const z = .14 + rnd() * .3, k = new T.Mesh(BOX, i % 3 ? s.m : s.m2); k.castShadow = true; k.scale.set(z, z, z); const p = [s.X + (rnd() - .5) * s.w0, .2 + rnd() * s.H, s.Z + (rnd() - .5) * s.d0]; k.position.set(...p); root.add(k); const T1 = .8 + rnd() * .6; const e = toSkip ? [(rnd() - .5) * 2.4, -.4, SZ + (rnd() - .5) * .8] : [p[0] + (rnd() - .5) * 2, -.2, p[2] + rnd() * 2]; bits.push({ k, v: [(e[0] - p[0]) / T1, (e[1] - p[1] + 7 * T1 * T1) / T1, (e[2] - p[2]) / T1], g: 14, t: T1, r: rnd() * 9 }); } dust(s.X, s.Z, s.w0, 9); }
function dust(x, z, w, n) { for (let i = 0; i < n; i++) { const k = new T.Mesh(SPH, PUF.clone()); k.position.set(x + (rnd() - .5) * w, .3, z + (rnd() - .5) * w); k.scale.setScalar(.15); root.add(k); bits.push({ k, v: [(rnd() - .5) * 2.2, .5 + rnd() * 1.4, (rnd() - .5) * 2.2], g: 0, t: .9, T: .9, puff: .3 + rnd() * .45 }); } }
let shake = 0, lift = null;
const down = s => { s.g.visible = false; s.pile.visible = true; };
const sitesOf = xs => xs.map(x => byId.get(x)).filter(Boolean);
const park = (s, i) => { s.pile.visible = false; s.g.visible = false; s.lawn.visible = true; const n0 = trees.length; plant({ x: s.x, y: s.y, w: s.w, h: s.h }, 1); trees.slice(n0).forEach((t, j) => setTimeout(() => { t.go = true; }, still ? 0 : 500 + i * 90 + j * 50)); treesDirty = true; };
const onBin = xs => { sitesOf(xs).forEach((s, i) => { if (still) down(s); else wreck(s, i * .16); }); if (still || !sitesOf(xs).length) fill(); };
const onBack = xs => { sitesOf(xs).forEach(s => { for (const b of balls) if (b.s === s) b.hit = true; s.pile.visible = false; s.g.visible = true; s.lawn.visible = false; s.k = .02; s.vk = 0; }); fill(); };
const onEmpty = xs => { lift = { t: 0 }; sitesOf(xs).forEach((s, i) => park(s, i)); if (still) { lift = null; fill(); } };
let yaw, yawTo, pit = .82, dist = 60, off = [0, 0], first = true, focusG = view3.g, focusI = view3.i, zoom = 1;
yaw = yawTo = W ? -.5 : -.42;
const region = () => { const w = innerWidth, h = innerHeight, p = !!document.body.dataset.open; return wide() ? { x: w > 1050 ? 340 : 285, y: 20, w: w - (w > 1050 ? 340 : 285) - (p ? (w > 1050 ? 410 : 345) : 20), h: h - 40 } : { x: 6, y: 92, w: w - 12, h: p ? h * .38 - 92 + 14 : h - 92 - 150 }; };
const V = new T.Vector3(), aim = (d, y) => { cam.position.set(Math.sin(y) * Math.cos(pit) * d, Math.sin(pit) * d, Math.cos(y) * Math.cos(pit) * d); cam.lookAt(0, 0, 0); cam.updateMatrixWorld(); };
function fit(r) { cam.aspect = innerWidth / innerHeight; cam.clearViewOffset(); cam.updateProjectionMatrix(); let a = 15, b = 160, box4; const pts = []; for (const x of [-1, 1]) for (const z of [-1, 1]) pts.push([x * (IW / 2 + .75), 0, z * (ID / 2 + .75)], [x * IW / 2 * .8, 2.8, z * ID / 2 * .8]); pts.push([0, -1.6, SZ + 1]);
  for (let i = 0; i < 16; i++) { const m = (a + b) / 2; aim(m, yaw); let x0 = 9, x1 = -9, y0 = 9, y1 = -9; for (const p of pts) { V.set(...p).project(cam); x0 = Math.min(x0, V.x); x1 = Math.max(x1, V.x); y0 = Math.min(y0, V.y); y1 = Math.max(y1, V.y); } box4 = [x0, x1, y0, y1]; if ((x1 - x0) / 2 * innerWidth < r.w && (y1 - y0) / 2 * innerHeight < r.h) b = m; else a = m; } const cx = ((box4[0] + box4[1]) / 4 + .5) * innerWidth, cy = (.5 - (box4[2] + box4[3]) / 4) * innerHeight; return { d: b, ox: cx - (r.x + r.w / 2), oy: cy - (r.y + r.h / 2) }; }
let F = null, key = '';
/* words over buildings */
const labs = $('#labs'), LB = []; labs.innerHTML = ''; const lab = (h, x, y, z, c, show, pr = 0) => { const e = document.createElement('div'); e.className = 'lab' + (c ? ' hot' : ''); if (c) e.style.setProperty('--c', c); e.innerHTML = h; labs.append(e); LB.push({ e, p: [x, y, z], show, pr }); };
for (const b of blocks) if (b.w * b.h > IW * ID * .045) lab(b.free ? 'Free' : `${esc(b.n)}<small data-area="${esc(b.n)}">${size(areas[b.n])}</small>`, b.x + b.w / 2, .9, b.y + b.h / 2, null, () => !view || view.k === 'inside', b.v);
for (const s of sites) { lab(`${esc(s.it.n)}<small>${size(s.it.gb)}</small>`, s.X, s.H + .5, s.Z, G[s.it.g].c, () => s.it.at === 'here' && s.g.visible && (focusI === s.it || focusG === s.it.g) && s.want === 1, s.it.gb); }
const relabel = () => { // also keeps towers honest when the list changes without a move to show
  for (const s of sites) { if (s.it.at === 'out') s.g.visible = false; else if (s.it.at === 'here' && !s.g.visible && !s.pile.visible && !s.lawn.visible) s.g.visible = true; }
  labs.querySelectorAll('[data-area]').forEach(e => { e.textContent = size(core.area(e.dataset.area)); }); };
LB.sort((a, b) => b.pr - a.pr);
const focus = (g, i) => { focusG = g; focusI = i; };
/* touch */
const ray = new T.Raycaster(), M2 = new T.Vector2(); const hit = e => { M2.set(e.clientX / innerWidth * 2 - 1, 1 - e.clientY / innerHeight * 2); ray.setFromCamera(M2, cam); return ray.intersectObjects([...sites.filter(s => s.g.visible && s.it.at === 'here').map(s => s.g), skip, low], true)[0]?.object; };
/* little cars going round the shore */
const cars = Array.from({ length: 7 }, (_, i) => { const k = box(mat(['#ff7a59', '#f2c14e', '#fdeee4', '#45b8a6'][i % 4]), .34, .16, .2, 0, .02, 0); k.castShadow = false; return { k, s: i * 7.3, v: 1 + (i % 3) * .25 }; }), CW = IW + .75, CD = ID + .75, CL = 2 * (CW + CD);
const frame = (dt, t) => {
  const r = region(), kk = [r.x, r.y, r.w, r.h].join(); if (kk !== key) { key = kk; const y = yaw; yaw = W ? -.5 : -.42; F = fit(r); yaw = y; } if (first) { dist = F.d; off = [F.ox, F.oy]; first = false; }
  dist = ez(dist, F.d / zoom, 7, dt); off[0] = ez(off[0], F.ox, 7, dt); off[1] = ez(off[1], F.oy, 7, dt); yaw = ez(yaw, yawTo + (still ? 0 : Math.sin(t * .22) * .03), 9, dt); shake *= Math.exp(-7 * dt); aim(dist, yaw); cam.setViewOffset(innerWidth, innerHeight, off[0] + Math.sin(t * 61) * shake * 7, off[1] + Math.cos(t * 53) * shake * 9, innerWidth, innerHeight);
  const any = focusG || focusI || false; lowM.color.lerp(tint.set(any ? '#3d2632' : '#6a4457'), 1 - Math.exp(-8 * dt)); winM.color.lerp(tint.set(any ? '#6e4c3c' : '#f4b878'), 1 - Math.exp(-8 * dt));
  for (const s of sites) { const hot = !any || focusG === s.it.g || focusI === s.it ; s.dim = ez(s.dim, hot ? 0 : 1, 9, dt); s.m.color.set(G[s.it.g].c).multiplyScalar(1 - s.dim * .7); s.m2.color.set(G[s.it.g].d).multiplyScalar(1 - s.dim * .6); s.wm.color.set('#fff0c8').multiplyScalar(1 - s.dim * .75);
    const a = (s.want - s.k) * 130 - s.vk * 11; s.vk += a * dt; s.k = Math.max(.02, s.k + s.vk * dt); if (still) s.k = s.want; const w = 1 + clamp((s.want - s.k) * .22, -.1, .14); s.g.scale.set(w, s.k, w); if (s.fly) { s.fly += dt; s.g.position.y = .09 + s.fly * s.fly * 9; s.g.rotation.y = s.fly * s.fly * 2; } }
  for (let i = balls.length; i--;) { const b = balls[i]; b.t += dt; if (b.t < 0) continue; b.g.visible = true; const u = b.t / .55; b.q.rotation.z = b.t < .55 ? 1.15 * Math.cos(u * Math.PI / 2) : -1.25 * Math.sin(Math.min(1, (b.t - .55) / .6) * Math.PI / 2); if (!b.hit && b.t >= .5) { b.hit = true; if (b.s.it.at !== 'here') { down(b.s); burst(b.s, true); shake = 1; setTimeout(fill, 900); } } if (b.t > 1.2) { root.remove(b.g); balls.splice(i, 1); } }
  for (let i = bits.length; i--;) { const b = bits[i]; b.t -= dt; b.v[1] -= b.g * dt; b.k.position.x += b.v[0] * dt; b.k.position.y += b.v[1] * dt; b.k.position.z += b.v[2] * dt; if (b.puff) { const q = 1 - b.t / b.T; b.k.scale.setScalar(.15 + q * b.puff); b.k.material.opacity = .5 * (1 - q); } else { b.k.rotation.x += b.r * dt; b.k.rotation.z += b.r * dt; } if (b.t <= 0) { root.remove(b.k); if (b.puff) b.k.material.dispose(); bits.splice(i, 1); } }
  if (lift) { lift.t += dt; const q = lift.t; skip.position.y = -1.2 + (q < 1 ? q * q * 16 : Math.max(0, 1 - (q - 1.1) / .7) ** 2 * 16); skip.rotation.z = Math.sin(q * 9) * .06 * Math.min(1, q * 2); if (q > 1 && filled) fill(); if (q > 1.8) { lift = null; skip.position.y = -1.2; skip.rotation.z = 0; dust(0, SZ, 3, 6); } }
  drawTrees(dt);
  for (const c of cars) { c.s = (c.s + (still ? 0 : c.v * dt)) % CL; let q = c.s; const p = c.k.position; if (q < CW) { p.x = -CW / 2 + q; p.z = CD / 2; c.k.rotation.y = 0; } else if ((q -= CW) < CD) { p.x = CW / 2; p.z = CD / 2 - q; c.k.rotation.y = Math.PI / 2; } else if ((q -= CD) < CW) { p.x = CW / 2 - q; p.z = -CD / 2; c.k.rotation.y = 0; } else { q -= CW; p.x = -CW / 2; p.z = -CD / 2 + q; c.k.rotation.y = Math.PI / 2; } }
  R.render(sc, cam);
  const used = []; for (const l of LB) { let on = l.show(); if (on) { V.set(...l.p).project(cam); let x = (V.x + 1) / 2 * innerWidth, y = (1 - V.y) / 2 * innerHeight; const w = l.w ||= l.e.offsetWidth, h = l.h ||= l.e.offsetHeight; x = clamp(x, w / 2 + 4, innerWidth - w / 2 - 4); const bx = [x - w / 2 - 2, y - h - 2, x + w / 2 + 2, y + 2]; if (used.some(u => bx[0] < u[2] && bx[2] > u[0] && bx[1] < u[3] && bx[3] > u[1])) on = false; else { used.push(bx); l.e.style.transform = `translate(${x - w / 2}px,${y - h}px)`; } } if (l.on !== on) { l.on = on; l.e.style.opacity = on ? 1 : 0; } }
};
fill();
const turn = dx => { yawTo = dn.a - dx * .006; };
return { frame, onBin, onBack, onEmpty, focus, relabel, hit, turn, yaw: () => yawTo, zoomBy: f => { zoom = clamp(zoom * f, .8, 1.7); }, grab: s => { s.vk = -3; }, busy: () => balls.length > 0 || !!lift, resize: () => { key = ''; },
  dispose() { root.traverse(o => { if (o.isInstancedMesh) o.dispose(); if (o.geometry && !SHARED.has(o.geometry)) o.geometry.dispose(); [].concat(o.material || []).forEach(m => m.dispose()); }); sc.remove(root); labs.innerHTML = ''; } };
}
/* one set of listeners for whichever city stands now */
let dirty = false, dn = null;
const size2 = () => { R.setSize(innerWidth, innerHeight, false); if (world && wide() !== W) dirty = true; world?.resize(); }; addEventListener('resize', size2); size2();
core.on('reset', () => { dirty = true; });
core.on('bin', xs => world?.onBin(xs));
core.on('back', xs => world?.onBack(xs));
core.on('empty', xs => world?.onEmpty(xs));
core.on('any', () => world?.relabel());
window.scene = { focus(g, i) { view3 = { g, i }; world?.focus(g, i); }, grew() {} };
cv.onpointerdown = e => { dn = { x: e.clientX, y: e.clientY, a: world?.yaw() ?? 0, m: 0 }; cv.setPointerCapture(e.pointerId); };
cv.onpointermove = e => { if (!world) return; if (dn) { const dx = e.clientX - dn.x; if (Math.abs(dx) + Math.abs(e.clientY - dn.y) > 9) dn.m = 1; if (dn.m) world.turn(dx); } else if (e.pointerType === 'mouse') { const o = world.hit(e); cv.style.cursor = o?.userData.s || o?.userData.skip ? 'pointer' : 'grab'; } };
cv.onpointerup = e => { const d = dn; dn = null; if (!d || d.m || !world) return; const o = world.hit(e); if (o?.userData.s) { const s = o.userData.s; world.grab(s); open('item', s.it); } else if (o?.userData.skip) open('bin'); else close(); };
cv.onpointercancel = () => { dn = null; };
cv.addEventListener('wheel', e => { e.preventDefault(); world?.zoomBy(1 - e.deltaY * .001); }, { passive: false });
loop((dt, t) => {
  if (dirty && !world?.busy()) { dirty = false; world?.dispose(); world = make(); world.focus(view3.g, view3.i); }
  world?.frame(dt, t);
});
