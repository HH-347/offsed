// Runs the finished desktop program on Windows and uses it like a person: opens files
// by name, types, saves, prints, closes it with unsaved changes and kills it.
//
//   node test/desktop.mjs path/to/offsed.exe [folder for screenshots]
//
// It goes through the DevTools port of WebView2, so this works on Windows only. For an
// administrator the port has to be opened in the registry first, see app.yml.
import { execFileSync, spawn } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as wait } from 'node:timers/promises';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { unzip } from './helpers.mjs';

const exe = resolve(process.argv[2]);
const shots = process.argv[3] && resolve(process.argv[3]);
if (shots) mkdirSync(shots, { recursive: true });
const examples = new URL('../../examples/', import.meta.url);
// a folder with a space and Chinese in its name, as many have
const dir = mkdtempSync(join(tmpdir(), 'offsed 测试 '));
const put = (from, name) => { const to = join(dir, name); copyFileSync(new URL(from, examples), to); return to; };
const PORT = 9333;
const kept = join(process.env.LOCALAPPDATA || '', 'io.github.hh-347.offsed', 'recovery');
const say = (title, text) => console.log(`${title}: ${text}`, process.env.GITHUB_ACTIONS ? `\n::notice title=${title}::${text}` : '');

// What went wrong, where it can be read without opening the log.
process.on('uncaughtException', (e) => {
  const more = [];
  const run = (what, ...cmd) => { try { more.push(`${what}: ${execFileSync(cmd[0], cmd.slice(1), { encoding: 'utf8' }).trim().slice(0, 1500)}`); } catch (x) { more.push(`${what}: ${x.message}`); } };
  if (process.platform === 'win32') {
    run('programs', 'powershell', '-NoProfile', '-Command', "Get-CimInstance Win32_Process | Where-Object { $_.Name -match 'offsed|msedgewebview2' } | ForEach-Object { $_.Name + ' ' + $_.CommandLine.Substring(0, [Math]::Min(700, $_.CommandLine.Length)) } | Select-Object -First 3");
    run('port', 'cmd', '/c', `netstat -ano | findstr ${PORT} || echo nobody listens`);
  }
  const text = [e.stack, ...more].join('\n');
  console.error(text);
  if (process.env.GITHUB_ACTIONS) console.log(`::error title=Windows run::${text.slice(0, 6000).replaceAll('%', '%25').replaceAll('\n', '%0A').replaceAll('\r', '')}`);
  process.exit(1);
});

async function until(what, test, ms = 20000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await test();
    if (v) return v;
    if (Date.now() > end) throw new Error(`waited in vain for ${what}`);
    await wait(100);
  }
}

let shot = 0;
async function start(...args) {
  const began = Date.now();
  const child = spawn(exe, args, { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` }, stdio: 'inherit' });
  let ended = null;
  child.on('exit', (code) => { ended = code ?? -1; });
  let why = '';
  const browser = await until('the window', () => {
    if (ended != null) throw new Error(`the program ended with ${ended}`);
    return chromium.connectOverCDP(`http://127.0.0.1:${PORT}`).catch((e) => { why = e.message; return null; });
  }, 60000).catch((e) => { throw new Error(`${e.message} (${why})`); });
  const page = await until('the page', () => browser.contexts()[0]?.pages().find((p) => /tauri/.test(p.url())));
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  await page.waitForFunction(() => window.offsed, null, { timeout: 30000 });
  const me = {
    page, errors, took: Date.now() - began,
    ended: () => ended,
    async picture(name) { if (shots) await page.screenshot({ path: join(shots, `${shot += 1}-${name}.png`) }).catch(() => {}); },
    // Ctrl+S, until the file has changed
    async save(path) {
      const was = statSync(path).mtimeMs;
      await page.keyboard.press('Control+s');
      await until(`${path} to be saved`, () => statSync(path).mtimeMs !== was);
      await wait(200);
      return unzip(readFileSync(path));
    },
    // the way Windows asks a program to close
    close() { execFileSync('taskkill', ['/PID', String(child.pid)], { stdio: 'ignore' }); },
    async kill() {
      if (ended == null) execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
      await until('the end', () => ended != null);
      await browser.close().catch(() => {});
      await until('WebView2 to end', async () => !(await fetch(`http://127.0.0.1:${PORT}/json/version`).catch(() => null)));
      await wait(500);
    },
  };
  return me;
}
const named = (app, name) => app.page.waitForFunction((n) => document.getElementById('docname')?.textContent === n, name);

// ---- Word
const letter = put('invitation.docx', '邀请函 one.docx');
let app = await start(letter);
await named(app, '邀请函 one.docx');
const first = app.page.locator('#doc p').first();
await first.click();
await app.page.keyboard.press('End');
await app.page.keyboard.type(' typed here');
let parts = await app.save(letter);
assert.match(parts['word/document.xml'], / typed here</);
await app.page.waitForFunction(() => document.getElementById('pages').textContent);
say('Word on Windows', `ready after ${app.took} ms; ${await app.page.locator('#pages').innerText()}; fonts: ${await app.page.evaluate(() => ['Calibri', 'SimSun', 'Microsoft YaHei', 'Segoe UI'].map((f) => { const c = document.createElement('canvas').getContext('2d'); c.font = '40px monospace'; const a = c.measureText('中文Wi').width; c.font = `40px "${f}", monospace`; return `${f} ${c.measureText('中文Wi').width !== a ? 'yes' : 'no'}`; }).join(', '))}`);
// printing puts whole pages in front of the system's dialog
await app.page.evaluate(() => { window.print = () => { window.__pages = document.querySelectorAll('#print .paper').length; }; });
await app.page.keyboard.press('Control+p');
await app.page.waitForFunction(() => window.__pages > 0);
await wait(500);
await app.page.keyboard.press('Shift');
await app.picture('word');
// closing with something unsaved asks, and Cancel keeps it open
await first.click();
await app.page.keyboard.type('x');
app.close();
await app.page.waitForSelector('.dialog');
await app.picture('close');
await app.page.click('.dialog >> text=/^(Cancel|取消)$/');
await wait(500);
assert.equal(app.ended(), null);
app.close();
await app.page.waitForSelector('.dialog');
await app.page.click(".dialog >> text=/^(Don't save|不保存)$/");
await until('the program to close', () => app.ended() != null);
assert.equal(app.ended(), 0);
assert.deepEqual(app.errors, []);
await app.kill();
assert.ok(!existsSync(kept) || !readdirSync(kept).some((f) => f.endsWith('.bin')), 'a copy was left behind');

// ---- Excel: a formula follows the cell it depends on
const book = put('budget.xlsx', '预算.xlsx');
app = await start(book);
await named(app, '预算.xlsx');
await app.page.waitForSelector('.sheet canvas');
const canvas = await app.page.locator('.sheet canvas').first().boundingBox();
await app.page.mouse.click(canvas.x + 430, canvas.y + 200);
await app.page.keyboard.type('=SUM(B2:B3)*2');
parts = await app.save(book); // without Enter
await app.picture('excel');
assert.match(parts['xl/worksheets/sheet1.xml'], /<f>SUM\(B2:B3\)\*2<\/f><v>3000<\/v>/);
say('Excel on Windows', `ready after ${app.took} ms; a typed formula was worked out and saved`);
assert.deepEqual(app.errors, []);
await app.kill();

// ---- PowerPoint
const deck = put('deck.pptx', 'deck.pptx');
app = await start(deck);
await named(app, 'deck.pptx');
const text = app.page.locator('.deck-stage .shp.own').first();
const box = await text.boundingBox();
await app.page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2);
await app.page.waitForSelector('.deck-stage .ProseMirror');
await app.page.keyboard.press('End');
await app.page.keyboard.type(' 2027');
parts = await app.save(deck);
await app.picture('powerpoint');
assert.match(parts['ppt/slides/slide1.xml'], / 2027<\/a:t>/);
say('PowerPoint on Windows', `ready after ${app.took} ms; changed text was saved`);
assert.deepEqual(app.errors, []);
// ---- killed with unsaved text: it is offered at the next start
await app.page.keyboard.type(' and more');
await until('a copy', () => existsSync(kept) && readdirSync(kept).some((f) => f.endsWith('.bin')), 40000);
await app.kill();
app = await start();
await app.page.click('.home-copies .btn.primary', { timeout: 10000 });
await named(app, 'deck.pptx');
await app.page.waitForFunction(() => /2027 and more/.test(document.querySelector('.deck-stage').textContent));
assert.equal(await app.page.evaluate(() => window.offsed.dirty()), true);
await app.picture('restored');
say('After a crash', 'the unsaved text came back');
assert.deepEqual(app.errors, []);
await app.kill();
console.log('all well');
process.exit(0);
