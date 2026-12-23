// Slides: every text can be changed, and what is not changed stays as it was.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { newPage, shutdown, file, unzip } from './helpers.mjs';

after(shutdown);

const at = (path, i = 1) => `.deck-stage .shp.own[data-i="${i}"] [data-path="${path}"]`;
const cells = (xml) => [...xml.matchAll(/<a:tc[ >].*?<\/a:tc>/gs)].map((m) => m[0]);
const texts = (xml) => [...xml.matchAll(/<a:p>.*?<\/a:p>/gs)].map((m) => [...m[0].matchAll(/<a:t>(.*?)<\/a:t>/gs)].map((x) => x[1]).join(''));
// a click on something selected starts typing in it
async function edit(app, sel) {
  const box = await app.page.locator(sel).boundingBox();
  await app.page.mouse.dblclick(box.x + box.width - 4, box.y + box.height / 2);
  await app.page.waitForSelector(`${sel} .ProseMirror`);
}

test('table cells and texts in a group can be changed, and nothing else changes', async () => {
  const app = await newPage();
  const bytes = file('slides.pptx');
  await app.open('deck.pptx', bytes);
  await edit(app, at('c1,0'));
  await app.page.keyboard.press('End');
  await app.page.keyboard.type('s');
  await app.page.keyboard.press('Tab'); // the next cell
  await app.page.waitForSelector(`${at('c1,1')} .ProseMirror`);
  await app.page.keyboard.type('5');
  // another cell, by a click while typing
  await app.page.click(at('c1,2'));
  await app.page.waitForSelector(`${at('c1,2')} .ProseMirror`);
  await app.page.keyboard.type('new & <b>');
  assert.equal(await app.page.evaluate(() => window.offsed.dirty()), true);
  await edit(app, at('g2/g0', 2));
  await app.page.keyboard.press('End');
  await app.page.keyboard.type(' down');
  const was = unzip(bytes);
  const now = unzip(await app.save('deck.pptx'));
  const changed = Object.keys(now).filter((k) => Buffer.compare(Buffer.from(now[k]), Buffer.from(was[k] ?? '')) !== 0);
  assert.deepEqual(changed, ['ppt/slides/slide1.xml']);
  const [a, b] = [cells(was['ppt/slides/slide1.xml']), cells(now['ppt/slides/slide1.xml'])];
  assert.deepEqual(a.map((c, i) => (c === b[i] ? 0 : i)).filter(Boolean), [3, 4, 5]);
  // the changed text looks as before: 12 pt, bold, red
  assert.match(b[3], /<a:r><a:rPr[^>]*sz="1200"[^>]*b="1"[^>]*>.*?C00000.*?<\/a:rPr><a:t>Pears<\/a:t><\/a:r>/s);
  assert.match(b[4], /<a:t>35<\/a:t>/);
  // text typed in an empty cell looks the way the cell says
  assert.match(b[5], /<a:r><a:rPr[^>]*sz="1100"[^>]*i="1"[^>]*\/?>.*?<a:t>new &amp; &lt;b(>|&gt;)<\/a:t>/s);
  assert.deepEqual(texts(now['ppt/slides/slide1.xml']).filter((x) => /the group|Deeper/.test(x)), ['In the group', 'Deeper down']);
  // it opens again with the new text
  await app.open('deck.pptx');
  assert.equal(await app.page.locator(at('c1,2')).innerText(), 'new & <b>');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a new line goes on in the look and the numbering of the one before', async () => {
  const app = await newPage();
  await app.open('deck.pptx', file('slides.pptx'));
  await app.page.click('.thumb >> nth=1');
  const bullets = () => app.page.$$eval('.deck-stage .shp.own[data-i="1"] p', (ps) => ps.map((p) => `${p.dataset.bu} ${p.textContent}`));
  assert.deepEqual(await bullets(), ['1. First', '2. Second', 'a) Inner', '3. Third']);
  await edit(app, at(''));
  await app.page.keyboard.press('Control+End');
  await app.page.keyboard.press('Enter');
  await app.page.keyboard.type('Fourth');
  assert.deepEqual(await bullets(), ['1. First', '2. Second', 'a) Inner', '3. Third', '4. Fourth']);
  assert.equal(await app.page.$eval('.deck-stage .shp.own[data-i="1"] p:last-child', (p) => Math.round(Number.parseFloat(getComputedStyle(p.querySelector('span') || p).fontSize))), 21); // 16 pt
  const xml = unzip(await app.save('deck.pptx'))['ppt/slides/slide2.xml'];
  const last = xml.match(/<a:p>(?:(?!<a:p>).)*Fourth.*?<\/a:p>/s)[0];
  assert.match(last, /buAutoNum type="arabicPeriod"/);
  assert.match(last, /<a:rPr[^>]*sz="1600"/);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('undo goes back step by step and is grey when there is nothing left', async () => {
  const app = await newPage();
  await app.open('deck.pptx', file('slides.pptx'));
  const button = (name) => `.tools [aria-label="${name}"]`;
  const can = async () => [await app.page.isEnabled(button('Undo')), await app.page.isEnabled(button('Redo'))];
  const said = () => app.page.locator(at('c1,0')).innerText();
  const before = await said();
  assert.deepEqual(await can(), [false, false]);
  await edit(app, at('c1,0'));
  await app.page.keyboard.press('End');
  await app.page.keyboard.type('XYZ');
  assert.deepEqual(await can(), [true, false]);
  // what was typed, without leaving the cell
  await app.page.click(button('Undo'));
  assert.equal(await said(), before);
  assert.deepEqual(await can(), [false, true]);
  await app.page.click(button('Redo'));
  assert.equal(await app.page.locator(`${at('c1,0')} .ProseMirror`).innerText(), `${before}XYZ`);
  await app.page.keyboard.press('Escape');
  await app.page.click('[aria-label="Duplicate this slide"]');
  assert.equal(await app.page.locator('.thumb').count(), 3);
  await app.page.click(button('Undo'));
  assert.equal(await app.page.locator('.thumb').count(), 2);
  assert.equal(await said(), `${before}XYZ`);
  await app.page.click(button('Undo'));
  assert.equal(await said(), before);
  assert.deepEqual(await can(), [false, true]);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('formatting goes to every cell of a selected table, and its size to its columns and rows', async () => {
  const app = await newPage();
  await app.open('deck.pptx', file('slides.pptx'));
  await app.page.click(at('c3,0'));
  await app.page.click('.tools [aria-label="Italic"]');
  await app.page.click('.tools [aria-label="Centre"]');
  const box = await app.page.locator('.deck-stage .shp.own.sel').boundingBox();
  await app.page.mouse.move(box.x + box.width, box.y + box.height);
  await app.page.mouse.down();
  await app.page.mouse.move(box.x + box.width * 1.5, box.y + box.height * 2, { steps: 4 });
  await app.page.mouse.up();
  const xml = unzip(await app.save('deck.pptx'))['ppt/slides/slide1.xml'];
  const filled = cells(xml).filter((c) => /<a:t>/.test(c));
  assert.equal(filled.length, 10);
  for (const c of filled) assert.match(c, /<a:pPr[^>]*algn="ctr".*<a:rPr[^>]*i="1"/s);
  const n = (re) => [...xml.matchAll(re)].reduce((a, m) => a + Number(m[1]), 0);
  assert.ok(Math.abs(n(/<a:gridCol w="(\d+)"/g) / (6 * 914400) - 1.5) < 0.02);
  // twice as high as it looked: its text needs more than the 2 inches its rows say
  const high = n(/<a:tr h="(\d+)"/g) / (2 * 914400);
  assert.ok(high > 2 && high < 2.5, String(high));
  assert.equal(n(/<a:gridCol w="(\d+)"/g), n(/<p:xfrm>.*?<a:ext cx="(\d+)"/gs));
  await app.page.click('.tools [aria-label="Undo"]');
  await app.page.click('.tools [aria-label="Undo"]');
  await app.page.click('.tools [aria-label="Undo"]');
  const back = unzip(await app.save('deck.pptx'))['ppt/slides/slide1.xml'];
  assert.deepEqual(cells(back), cells(unzip(file('slides.pptx'))['ppt/slides/slide1.xml']));
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a table pasted into a slide keeps what it says', async () => {
  const app = await newPage();
  await app.open('deck.pptx', file('slides.pptx'));
  await app.page.click('.thumb >> nth=1');
  await edit(app, at(''));
  await app.page.keyboard.press('Control+End');
  await app.page.evaluate(() => {
    const d = new DataTransfer();
    d.setData('text/html', '<p>before</p><table><tr><td>one</td><td><b>two</b></td></tr></table><img src="data:image/gif;base64,R0lGODlhAQABAAAAACw="><p>after</p>');
    document.querySelector('.ProseMirror').dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true }));
  });
  const xml = unzip(await app.save('deck.pptx'))['ppt/slides/slide2.xml'];
  assert.deepEqual(texts(xml).slice(-4), ['Thirdbefore', 'one', 'two', 'after']);
  assert.match(xml, /<a:rPr[^>]*b="1"[^>]*\/?>(<\/a:rPr>)?<a:t>two/);
  assert.deepEqual(app.errors, []);
  await app.close();
});
