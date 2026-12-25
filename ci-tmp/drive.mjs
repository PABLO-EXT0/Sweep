// Temporary: drives the installed release build on a CI emulator, on made-up files.
import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
const PKG = 'space.vortexmc.sweep';
const adb = (...a) => execFileSync('adb', a, { maxBuffer: 1 << 26 }).toString().trim();
const sh = c => { try { return adb('shell', c); } catch { return ''; } };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const shot = n => writeFileSync(`out/${n}.png`, execFileSync('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1 << 26 }));
const say = (...a) => console.log('>>', ...a);
let ws, seq = 0; const waiting = new Map();
async function attach() {
  for (let i = 0; i < 60; i++) {
    await sleep(2000);
    const pid = sh(`pidof ${PKG}`); if (!pid) continue;
    try {
      adb('forward', 'tcp:9222', `localabstract:webview_devtools_remote_${pid}`);
      const page = (await (await fetch('http://127.0.0.1:9222/json')).json()).find(t => t.type === 'page');
      ws = new WebSocket(page.webSocketDebuggerUrl);
      await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
      ws.onmessage = e => { const m = JSON.parse(e.data); waiting.get(m.id)?.(m); };
      return say('attached to pid', pid);
    } catch (e) { say('not attached yet', e.message || e.type); }
  }
  throw new Error('could not attach to the page');
}
async function js(expression) {
  const id = ++seq;
  const m = await new Promise((ok, no) => { waiting.set(id, ok); ws.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, returnByValue: true, awaitPromise: true } })); setTimeout(() => no(new Error('page did not answer: ' + expression)), 30000); });
  if (m.result?.exceptionDetails) throw new Error(JSON.stringify(m.result.exceptionDetails));
  return m.result.result.value;
}
const text = () => js('document.body.innerText');
async function until(what, expression, tries = 60) {
  for (let i = 0; i < tries; i++) { if (await js(expression)) return say('ok:', what); await sleep(1000); }
  say('PAGE TEXT:', await text()); shot('failed'); throw new Error('never happened: ' + what);
}
const click = async q => { await until('found ' + q, `!!document.querySelector(${JSON.stringify(q)})`); await js(`document.querySelector(${JSON.stringify(q)}).click()`); };
const list = () => sh('find /sdcard/Download /sdcard/.sweep-bin /sdcard/Movies -type f | sort');

execFileSync('sh', ['-c', 'mkdir -p out; head -c 3000000 /dev/urandom > out/a; head -c 2000000 /dev/urandom > out/v']);
for (const [f, t] of [['out/a', 'Download/report.pdf'], ['out/a', 'Download/report (1).pdf'], ['out/v', 'Movies/clip.mp4']]) adb('push', f, `/sdcard/${t}`);
sh('head -c 1500000 /dev/urandom > /sdcard/Download/oldthing.zip; touch -d 2025-01-01 /sdcard/Download/oldthing.zip');
say('before:\n' + list());
adb('logcat', '-c');
try {
  sh(`am start -n ${PKG}/.MainActivity`);
  await attach();
  await until('permission screen', "document.body.innerText.includes('needs to see your files')");
  await sleep(3000); shot('1-permission');
  await click('#cover button');
  await sleep(6000); shot('2-android-settings');
  say('on top after Allow access:', sh('dumpsys activity activities | grep -m1 ResumedActivity'));
  sh(`appops set ${PKG} MANAGE_EXTERNAL_STORAGE allow`);
  sh('input keyevent BACK');
  await sleep(4000);
  if (!sh(`pidof ${PKG}`)) { say('restarted after permission'); sh(`am start -n ${PKG}/.MainActivity`); await attach(); }
  await until('first scan finished', "document.querySelector('#state h1')?.textContent.includes('free') && document.querySelector('#cover').hidden", 120);
  await sleep(3000); shot('3-scanned'); say('PAGE TEXT:', await text());
  sh('input keyevent 4'); sh(`am start -n ${PKG}/.MainActivity`); await sleep(3000);
  if (!sh(`pidof ${PKG}`)) throw new Error('app gone');
  await attach();
  await until('scan shown again', "document.querySelector('#state h1')?.textContent.includes('free') && document.querySelector('#cover').hidden", 120);
  await click('#chips [data-g="twin"]'); await sleep(2000); shot('4-saved-twice'); say('PAGE TEXT:', await text());
  await click('#panel [data-a="bin"]');
  await until('moved to the bin', "document.querySelector('#toast').innerText.includes('to the bin') && !document.querySelector('#toast').innerText.startsWith('Moving')");
  shot('5-binned'); say('after binning:\n' + list());
  await click('#b-bin'); await sleep(2000); shot('6-bin'); say('PAGE TEXT:', await text());
  await click('#panel [data-back="0"]');
  await until('put back', "document.querySelector('#toast').innerText.includes('Put back')");
  await sleep(2000); shot('7-put-back'); say('after put back:\n' + list());
  adb('shell', `am force-stop ${PKG}`); sh(`am start -n ${PKG}/.MainActivity`); await sleep(10000);
  say('second start, pid:', sh(`pidof ${PKG}`) || 'DEAD'); shot('8-second-start');
} finally {
  writeFileSync('out/logcat.txt', adb('logcat', '-d'));
  say('crashes:', sh("logcat -d -b crash | head -60") || 'none');
}
process.exit(0);
