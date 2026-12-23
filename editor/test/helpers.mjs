// Drives the built page (dist/index.html) in a real Chrome, the way a person would:
// Ctrl+O, typing, Ctrl+S. The file dialogs are replaced by a small in-memory disk.
import { chromium } from 'playwright-core';
import { unzipSync, zipSync, strToU8, strFromU8 } from 'fflate';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const PAGE = process.env.OFFSED_PAGE || new URL('../dist/index.html', import.meta.url).href;
const local = '/usr/bin/google-chrome';
export const file = (name) => new Uint8Array(readFileSync(fileURLToPath(new URL(`files/${name}`, import.meta.url))));

let browser = null;
export async function launch() {
  browser ||= await chromium.launch({
    ...(process.env.CHROME || existsSync(local) ? { executablePath: process.env.CHROME || local } : { channel: 'chrome' }),
    args: ['--no-sandbox'],
  });
  return browser;
}
export async function shutdown() { await browser?.close(); browser = null; }

function fakeDisk() {
  const disk = (window.__disk = new Map());
  window.__next = []; // the names the next file dialogs give back
  const handle = (name) => ({
    kind: 'file', name,
    getFile: async () => new File([disk.get(name)], name),
    requestPermission: async () => 'granted',
    createWritable: async () => {
      const parts = [];
      return { write: async (b) => { parts.push(b); }, close: async () => { disk.set(name, new Uint8Array(await new Blob(parts).arrayBuffer())); } };
    },
  });
  window.showOpenFilePicker = async () => {
    const n = window.__next.shift();
    if (!n) throw new DOMException('cancelled', 'AbortError');
    return [handle(n)];
  };
  window.showSaveFilePicker = async ({ suggestedName }) => {
    window.__suggested = suggestedName;
    const n = window.__next.length ? window.__next.shift() : suggestedName;
    if (!n) throw new DOMException('cancelled', 'AbortError');
    return handle(n);
  };
}

export async function newPage(opts = {}) {
  const b = await launch();
  const ctx = await b.newContext({ viewport: { width: 1280, height: 860 }, locale: opts.locale || 'en-US', ...opts.context });
  const app = new App(ctx);
  // only what really leaves the page: the browser reports a request its policy refused as well
  await ctx.route(/^https?:/, (r) => { app.requests.push(r.request().url()); return r.abort(); });
  await app.reopen();
  return app;
}

export class App {
  constructor(ctx) { this.ctx = ctx; this.errors = []; this.requests = []; }
  // Starts offsed (again) in the same browser profile.
  async reopen() {
    this.page = await this.ctx.newPage();
    this.page.on('pageerror', (e) => this.errors.push(String(e?.stack || e)));
    this.page.on('console', (m) => { if (m.type() === 'error') this.errors.push(m.text()); });
    await this.page.addInitScript(fakeDisk);
    await this.page.goto(PAGE);
    await this.page.waitForFunction(() => window.offsed);
  }
  async close() { await this.ctx.close(); }
  async put(name, bytes) {
    await this.page.evaluate(([n, b64]) => {
      window.__disk.set(n, Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
    }, [name, Buffer.from(bytes).toString('base64')]);
  }
  async get(name) {
    const b64 = await this.page.evaluate((n) => {
      const b = window.__disk.get(n);
      if (!b) return null;
      let s = '';
      for (let i = 0; i < b.length; i += 32768) s += String.fromCharCode(...b.subarray(i, i + 32768));
      return btoa(s);
    }, name);
    return b64 == null ? null : new Uint8Array(Buffer.from(b64, 'base64'));
  }
  // Open a file the way Ctrl+O does.
  async open(name, bytes) {
    if (bytes) await this.put(name, bytes);
    await this.page.evaluate((n) => { window.__next.push(n); }, name);
    await this.page.keyboard.press('Control+o');
    const shell = /\.(xls|csv)/i.test(name) ? '.sheet-shell' : /\.ppt/i.test(name) ? '.deck-shell' : '.desk .page';
    await this.page.waitForSelector(shell);
    await this.page.waitForFunction((n) => document.getElementById('docname')?.textContent === n, name);
    if (/\.(xls|csv)/i.test(name)) await this.page.waitForSelector('.sheet canvas');
  }
  // Ctrl+S, then the bytes that were written.
  async save(name) {
    await this.page.evaluate((n) => { window.__before = window.__disk.get(n); }, name);
    await this.page.keyboard.press('Control+s');
    await this.page.waitForFunction((n) => window.__disk.get(n) && window.__disk.get(n) !== window.__before, name, { timeout: 15000 });
    return this.get(name);
  }
  async saveAs(name) {
    await this.page.evaluate((n) => { window.__next.push(n); window.__before = window.__disk.get(n); }, name);
    await this.page.keyboard.press('Control+Shift+S');
    await this.page.waitForFunction((n) => window.__disk.get(n) && window.__disk.get(n) !== window.__before, name, { timeout: 15000 });
    return this.get(name);
  }
  toast() { return this.page.locator('#toast').textContent(); }
}

// ---- looking inside Office files
export const unzip = (bytes) => {
  const z = unzipSync(bytes);
  return Object.fromEntries(Object.entries(z).map(([k, v]) => [k, /\.(xml|rels|vml)$/.test(k) ? strFromU8(v) : v]));
};
export const zip = (parts) => zipSync(Object.fromEntries(Object.entries(parts).map(([k, v]) => [k, typeof v === 'string' ? strToU8(v) : v])));
// Change one part of a file: patch(bytes, 'word/document.xml', (xml) => ...)
export const patch = (bytes, name, fn) => {
  const p = unzip(bytes);
  p[name] = fn(p[name]);
  return zip(p);
};
