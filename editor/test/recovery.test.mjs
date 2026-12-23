// Work that was not saved can be had back after a crash.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { newPage, shutdown, file, unzip } from './helpers.mjs';

after(shutdown);

// Two pages of the same browser profile; the first is killed before it saves.
async function crashAndReturn(app) {
  await app.page.evaluate(() => window.offsed.copyNow());
  await app.page.close({ runBeforeUnload: false });
  await app.reopen();
}

test('unsaved Word text comes back after a crash', async () => {
  const app = await newPage();
  await app.page.click('.home-actions button >> nth=0');
  await app.page.waitForSelector('.doc');
  await app.page.keyboard.type('Words that were never saved');
  await crashAndReturn(app);
  await app.page.click('.home-copies .btn.primary');
  await app.page.getByText('Words that were never saved').waitFor();
  assert.match(await app.page.title(), /^●/); // still not saved
  assert.equal(await app.page.evaluate(() => window.offsed.dirty()), true);
  const now = unzip(await app.save('Untitled.docx'));
  assert.match(now['word/document.xml'], /Words that were never saved/);
  // saved: there is nothing left to offer
  await app.page.close();
  await app.reopen();
  await app.page.waitForTimeout(300);
  assert.equal(await app.page.locator('.home-copies').isVisible(), false);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('an unsaved workbook comes back whole, and a copy can be thrown away', async () => {
  const app = await newPage();
  await app.open('book.xlsx', file('workbook.xlsx'));
  await app.page.evaluate(() => { const s = window.offsed.sheet(); s.model.setUserInput(0, 40, 1, 'not saved'); });
  await crashAndReturn(app);
  await app.page.locator('.home-copies .r-name', { hasText: 'book.xlsx' }).waitFor();
  await app.page.click('.home-copies .btn.primary');
  await app.page.waitForSelector('.sheet canvas');
  assert.equal(await app.page.evaluate(() => window.offsed.sheet().model.getFormattedCellValue(0, 40, 1)), 'not saved');
  const now = unzip(await app.saveAs('again.xlsx'));
  assert.ok(now['xl/charts/chart1.xml']);
  await app.page.evaluate(() => { const s = window.offsed.sheet(); s.model.setUserInput(0, 41, 1, 'x'); });
  await crashAndReturn(app);
  await app.page.locator('.home-copies .btn:not(.primary)').click();
  await app.page.waitForFunction(() => !document.querySelector('.copy-item'));
  await app.page.close();
  await app.reopen();
  await app.page.waitForTimeout(300);
  assert.equal(await app.page.locator('.home-copies').isVisible(), false);
  await app.close();
});

test('text being typed on a slide counts as unsaved', async () => {
  const app = await newPage();
  await app.page.click('.home-actions button >> nth=2');
  await app.page.waitForSelector('.deck-shell .shp.own');
  await app.page.locator('.shp.own').first().dblclick();
  await app.page.keyboard.type('My title');
  assert.equal(await app.page.evaluate(() => window.offsed.dirty()), true);
  await app.page.click('button[aria-label="Home"]');
  await app.page.waitForSelector('.dialog');
  await app.page.keyboard.press('Escape');
  const now = unzip(await app.save('Untitled.pptx'));
  assert.match(now['ppt/slides/slide1.xml'], /My title/);
  // typing goes on after Ctrl+S
  await app.page.keyboard.type(' goes on');
  assert.match(unzip(await app.save('Untitled.pptx'))['ppt/slides/slide1.xml'], /My title goes on/);
  assert.deepEqual(app.errors, []);
  await app.close();
});
