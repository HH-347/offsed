// Copies of unsaved work, in case the program or the computer stops before the
// person saves. A copy is made while there are unsaved changes and is deleted
// when they are saved or given up on purpose.
import { host } from './host.js';

const FIRST = 15000; // how long after a change the first copy is made
const EVERY = 30000; // and the next ones, unless making one takes long

// ---------------------------------------------------------------- where copies are kept

// In a browser: its database. A lock that lasts as long as the page tells other
// pages that a copy still has its owner.
const DB = 'offsed-recovery';
const db = () => new Promise((resolve, reject) => {
  const r = indexedDB.open(DB, 1);
  r.onupgradeneeded = () => r.result.createObjectStore('copies', { keyPath: 'id' });
  r.onsuccess = () => resolve(r.result);
  r.onerror = () => reject(r.error);
});
const ask = async (mode, fn) => {
  const d = await db();
  try {
    return await new Promise((resolve, reject) => {
      const r = fn(d.transaction('copies', mode).objectStore('copies'));
      r.onsuccess = () => resolve(r.result);
      r.onerror = () => reject(r.error);
    });
  } finally { d.close(); }
};

const inBrowser = {
  id: null,
  async keep(meta, bytes) {
    if (!this.id) {
      this.id = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
      navigator.locks?.request(`${DB}:${this.id}`, () => new Promise(() => {}));
    }
    await ask('readwrite', (s) => s.put({ ...meta, id: this.id, time: Date.now(), bytes }));
  },
  async clear() { if (this.id) await ask('readwrite', (s) => s.delete(this.id)); },
  async list() {
    const held = new Set((await navigator.locks?.query())?.held?.map((l) => l.name));
    const all = await ask('readonly', (s) => s.getAll());
    return all.filter((c) => c.id !== this.id && !held.has(`${DB}:${c.id}`)).map(({ bytes, ...c }) => c);
  },
  async read(id) { return (await ask('readonly', (s) => s.get(id)))?.bytes; },
  async drop(id) { await ask('readwrite', (s) => s.delete(id)); },
};

const store = host.recovery || inBrowser;

// ---------------------------------------------------------------- making copies

let source = null; // { dirty(), stamp(), copy() → { name, path, bytes } }
let copied = null; // the stamp of the last copy
let kept = false; // is there a copy?
let timer = 0;
let busy = Promise.resolve();

export function startRecovery(s) {
  source = s;
  timer = setTimeout(tick, FIRST);
  // a phone may stop a page that is not in front at any time
  document.addEventListener('visibilitychange', () => { if (document.hidden) now(); });
}

async function tick() {
  const cost = await now();
  timer = setTimeout(tick, Math.max(EVERY, cost * 20));
}

// Makes a copy if something changed since the last one. Resolves with the time it took.
export function now() {
  busy = busy.then(async () => {
    if (!source || !source.dirty()) { await forget(); return 0; }
    if (kept && source.stamp() === copied) return 0;
    const start = performance.now();
    try {
      const { bytes, ...meta } = source.copy();
      const stamp = source.stamp();
      const cost = performance.now() - start;
      await store.keep(meta, bytes);
      copied = stamp;
      kept = true;
      return cost;
    } catch (e) {
      console.warn('no recovery copy:', e);
      return performance.now() - start;
    }
  });
  return busy;
}

async function forget() {
  if (!kept) return;
  kept = false;
  copied = null;
  await store.clear().catch(() => {});
}

// The work was saved, or given up: its copy goes.
export function forgetCopy() {
  busy = busy.then(forget);
  return busy;
}

// ---------------------------------------------------------------- what is left from before

const DAY = 24 * 3600 * 1000;
export async function leftCopies() {
  try {
    const list = await store.list();
    const old = list.filter((c) => Date.now() - c.time > 60 * DAY);
    for (const c of old) await store.drop(c.id).catch(() => {});
    return list.filter((c) => !old.includes(c)).sort((a, b) => b.time - a.time);
  } catch { return []; }
}
export const readCopy = (id) => store.read(id);
export const dropCopy = (id) => store.drop(id).catch(() => {});
