// Spreadsheets: what a person types arrives in the file, and nothing else changes.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { newPage, shutdown, file, unzip, zip, patch } from './helpers.mjs';

after(shutdown);

const cell = (xml, ref) => new RegExp(`<c r="${ref}"[^>]*?(?:/>|>.*?</c>)`, 's').exec(xml)?.[0] ?? '';
const strings = (p) => [...p['xl/sharedStrings.xml'].matchAll(/<si>(.*?)<\/si>/gs)].map((m) => [...m[1].matchAll(/<t[^>]*>(.*?)<\/t>/gs)].map((x) => x[1]).join(''));
const text = (p, sheet, ref) => {
  const c = cell(p[`xl/worksheets/${sheet}.xml`], ref);
  const v = /<v>(.*?)<\/v>/s.exec(c)?.[1];
  return / t="s"/.test(c) ? strings(p)[Number(v)] : v;
};
// Click the box with the cell's name and go there.
async function select(app, row, column) {
  await app.page.evaluate(([r, c]) => { const s = window.offsed.sheet(); s.model.setSelectedCell(r, c); s.refresh(); s.focus(); }, [row, column]);
}
const show = (app, row, column, sheet = 0) => app.page.evaluate(([s, r, c]) => window.offsed.sheet().model.getFormattedCellValue(s, r, c), [sheet, row, column]);

test('an edit changes its cell and nothing else in the file', async () => {
  const app = await newPage();
  const bytes = file('workbook.xlsx');
  await app.open('book.xlsx', bytes);
  await select(app, 40, 1);
  await app.page.keyboard.type('new here');
  await app.page.keyboard.press('Enter');
  const was = unzip(bytes);
  const now = unzip(await app.save('book.xlsx'));
  assert.equal(text(now, 'sheet1', 'A40'), 'new here');
  assert.deepEqual(Object.keys(was).filter((k) => !(k in now) && k !== 'xl/calcChain.xml'), []);
  const changed = Object.keys(now).filter((k) => Buffer.compare(Buffer.from(now[k]), Buffer.from(was[k] ?? '')) !== 0);
  assert.deepEqual(changed.sort().filter((k) => !/workbook\.xml|Content_Types/.test(k)), ['xl/sharedStrings.xml', 'xl/worksheets/sheet1.xml']);
  // the sheet around the cells is word for word what it was
  const around = (x) => x.replace(/^<\?xml.*?\?>\s*/, '').replace(/<sheetData>.*<\/sheetData>/s, '').replace(/<dimension[^>]*>/, '').replace(/<sheetViews>.*<\/sheetViews>/s, '');
  assert.equal(around(now['xl/worksheets/sheet1.xml']), around(was['xl/worksheets/sheet1.xml']));
  for (const part of ['dataValidations', 'conditionalFormatting', 'pageSetup', 'drawing']) assert.match(now['xl/worksheets/sheet1.xml'], new RegExp(`<${part}`));
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('Ctrl+S takes the cell that is being typed in', async () => {
  const app = await newPage();
  await app.open('book.xlsx', file('workbook.xlsx'));
  await select(app, 40, 2);
  await app.page.keyboard.type('still typing');
  assert.equal(await app.page.evaluate(() => window.offsed.sheet().dirty), true);
  const now = unzip(await app.save('book.xlsx'));
  assert.equal(text(now, 'sheet1', 'B40'), 'still typing');
  assert.equal(await app.page.evaluate(() => window.offsed.sheet().dirty), false);
  // and typing goes on where it was
  await app.page.keyboard.type('again');
  assert.equal(text(unzip(await app.save('book.xlsx')), 'sheet1', 'B40'), 'again');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('leaving while a cell is being typed in asks first', async () => {
  const app = await newPage();
  await app.open('book.xlsx', file('workbook.xlsx'));
  await select(app, 40, 2);
  await app.page.keyboard.type('unsaved');
  await app.page.click('button[aria-label="Home"]');
  await app.page.waitForSelector('.dialog');
  await app.page.click('.dialog .btn.primary');
  await app.page.waitForSelector('.home');
  assert.equal(text(unzip(await app.get('book.xlsx')), 'sheet1', 'B40'), 'unsaved');
  await app.close();
});

test('a workbook with macros stays one, and can be saved without them', async () => {
  const parts = unzip(file('workbook.xlsx'));
  parts['xl/vbaProject.bin'] = new Uint8Array([1, 2, 3]);
  parts['[Content_Types].xml'] = parts['[Content_Types].xml']
    .replace('application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml', 'application/vnd.ms-excel.sheet.macroEnabled.main+xml')
    .replace('</Types>', '<Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/></Types>');
  parts['xl/_rels/workbook.xml.rels'] = parts['xl/_rels/workbook.xml.rels']
    .replace('</Relationships>', '<Relationship Id="rIdV" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>');
  const app = await newPage();
  await app.open('macros.xlsm', zip(parts));
  await select(app, 40, 1);
  await app.page.keyboard.type('x');
  const kept = unzip(await app.save('macros.xlsm'));
  assert.ok(kept['xl/vbaProject.bin']);
  assert.match(kept['[Content_Types].xml'], /sheet\.macroEnabled\.main\+xml/);
  const plain = unzip(await app.saveAs('plain.xlsx'));
  assert.equal(plain['xl/vbaProject.bin'], undefined);
  assert.match(plain['[Content_Types].xml'], /spreadsheetml\.sheet\.main\+xml/);
  assert.doesNotMatch(plain['xl/_rels/workbook.xml.rels'], /vbaProject/);
  assert.equal(text(plain, 'sheet1', 'A40'), 'x');
  await app.close();
});

test('Chinese can be typed straight into a cell', async () => {
  const app = await newPage();
  await app.open('book.xlsx', file('workbook.xlsx'));
  await select(app, 40, 1);
  const cdp = await app.ctx.newCDPSession(app.page);
  const key = { type: 'rawKeyDown', key: 'n', code: 'KeyN', windowsVirtualKeyCode: 229, nativeVirtualKeyCode: 229 };
  await cdp.send('Input.dispatchKeyEvent', key);
  await cdp.send('Input.imeSetComposition', { text: 'n', selectionStart: 1, selectionEnd: 1 });
  await cdp.send('Input.imeSetComposition', { text: 'ni hao', selectionStart: 6, selectionEnd: 6 });
  assert.equal(await app.page.evaluate(() => getComputedStyle(document.activeElement).opacity), '1');
  await cdp.send('Input.insertText', { text: '你好' });
  await cdp.send('Input.imeSetComposition', { text: 'shi', selectionStart: 3, selectionEnd: 3 });
  await cdp.send('Input.insertText', { text: '世界' });
  await app.page.keyboard.press('Enter');
  assert.equal(await show(app, 40, 1), '你好世界');
  // a full-width mark comes without putting a word together
  await cdp.send('Input.dispatchKeyEvent', key);
  await cdp.send('Input.insertText', { text: '，' });
  await app.page.keyboard.press('Enter');
  assert.equal(await show(app, 41, 1), '，');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('copy, cut and paste still work from the keyboard', async () => {
  const app = await newPage({ context: { permissions: ['clipboard-read', 'clipboard-write'] } });
  await app.open('book.xlsx', file('workbook.xlsx'));
  await select(app, 40, 1);
  await app.page.keyboard.type('0012');
  await app.page.keyboard.press('Enter');
  await app.page.keyboard.press('ArrowUp');
  await app.page.keyboard.press('Control+c');
  await app.page.keyboard.press('ArrowRight');
  await app.page.keyboard.press('Control+v');
  assert.equal(await show(app, 40, 2), await show(app, 40, 1));
  await app.page.keyboard.press('Control+z');
  assert.equal(await show(app, 40, 2), '');
  await app.close();
});

test('dates are read the way they are written where the person is', async () => {
  for (const [locale, timezoneId, typed, iso] of [
    ['en-US', 'Asia/Singapore', '23/12/2026', 46379],
    ['en-US', 'America/New_York', '12/23/2026', 46379],
    ['zh-CN', 'Asia/Shanghai', '2026/12/23', 46379],
  ]) {
    const app = await newPage({ locale, context: { timezoneId } });
    await app.open('book.xlsx', file('workbook.xlsx'));
    await select(app, 40, 1);
    await app.page.keyboard.type(typed);
    const p = unzip(await app.save('book.xlsx'));
    assert.equal(text(p, 'sheet1', 'A40'), String(iso), `${locale} ${timezoneId}`);
    await app.close();
  }
});

// ---- sorting, filtering, finding

const LIST = [
  ['Name', 'Amount', 'Day', 'Double'],
  ['Pear', 30, 46379, '=B2*2'],
  ['apple', 5, 46023, '=B3*2'],
  ['李明', 12, 46379, '=B4*2'],
  ['', 7, 46100, '=B5*2'],
  ['Fig', 100, 46101, '=B6*2'],
  ['陈一', 1, 46379, '=B7*2'],
];
// Fills a new workbook with the list.
async function list(app) {
  await app.page.click('.home-actions button >> nth=1');
  await app.page.waitForSelector('.sheet canvas');
  await app.page.evaluate((rows) => {
    const s = window.offsed.sheet();
    rows.forEach((row, r) => row.forEach((v, c) => { if (v !== '') s.model.setUserInput(0, r + 1, c + 1, String(v)); }));
    s.model.updateRangeStyle({ sheet: 0, row: 2, column: 3, width: 1, height: 6 }, 'num_fmt', 'yyyy-mm-dd');
    s.model.setSelectedCell(3, 2);
    s.refresh();
  }, LIST);
}
const column = (app, c, last = 7) => app.page.evaluate(([col, n]) => {
  const m = window.offsed.sheet().model;
  return Array.from({ length: n }, (_, i) => m.getFormattedCellValue(0, i + 1, col));
}, [c, last]);
const hiddenRows = (app, last = 7) => app.page.evaluate((n) => {
  const m = window.offsed.sheet().model;
  return Array.from({ length: n }, (_, i) => i + 1).filter((r) => m.getRowHeight(0, r) === 0);
}, last);

test('a table is sorted by the column of the selected cell', async () => {
  const app = await newPage();
  await list(app);
  await app.page.click('[aria-label="Sort A to Z"]');
  assert.deepEqual(await column(app, 2), ['Amount', '1', '5', '7', '12', '30', '100']);
  assert.deepEqual(await column(app, 1), ['Name', '陈一', 'apple', '', '李明', 'Pear', 'Fig']);
  assert.deepEqual(await column(app, 4), ['Double', '2', '10', '14', '24', '60', '200']);
  assert.match(await app.toast(), /first row stayed/);
  await select(app, 2, 1);
  await app.page.click('[aria-label="Sort Z to A"]');
  // Chinese by its sound, blank cells last
  assert.deepEqual(await column(app, 1), ['Name', '李明', '陈一', 'Pear', 'Fig', 'apple', '']);
  await app.page.keyboard.press('Control+z');
  await app.page.keyboard.press('Control+z');
  assert.deepEqual(await column(app, 2), LIST.map((r) => String(r[1])));
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a filter hides rows, is saved the way Excel does it, and comes back', async () => {
  const app = await newPage();
  await list(app);
  await app.page.click('[aria-label="Filter (Ctrl+Shift+L)"]');
  assert.equal(await app.page.locator('.ic-filter-button').count(), 4);
  // only the Pear and the Fig
  await app.page.locator('.ic-filter-button').first().click();
  await app.page.getByLabel('All', { exact: true }).uncheck();
  await app.page.locator('.ic-filter-item', { hasText: 'Pear' }).click();
  await app.page.locator('.ic-filter-item', { hasText: 'Fig' }).click();
  await app.page.click('.ic-filter-ok');
  assert.deepEqual(await hiddenRows(app), [3, 4, 5, 7]);
  // and of these one day
  await app.page.locator('.ic-filter-button').nth(2).click();
  assert.equal(await app.page.locator('.ic-filter-item').count(), 3);
  await app.page.locator('.ic-filter-item', { hasText: '2026-03-20' }).click();
  await app.page.click('.ic-filter-ok');
  assert.deepEqual(await hiddenRows(app), [3, 4, 5, 6, 7]);

  const saved = await app.save('Untitled.xlsx');
  const p = unzip(saved);
  assert.match(p['xl/worksheets/sheet1.xml'], /<row r="3"[^>]*hidden="1"/);
  const filter = '<autoFilter ref="A1:D7"><filterColumn colId="0"><filters><filter val="Fig"/><filter val="Pear"/></filters></filterColumn><filterColumn colId="2"><filters><dateGroupItem year="2026" month="12" day="23" dateTimeGrouping="day"/></filters></filterColumn></autoFilter>';
  assert.ok(p['xl/worksheets/sheet1.xml'].includes(filter), p['xl/worksheets/sheet1.xml'].match(/<autoFilter.*<\/autoFilter>/s)?.[0]);
  assert.match(p['xl/workbook.xml'], /<definedName name="_xlnm\._FilterDatabase"[^>]*>Sheet1!\$A\$1:\$D\$7<\/definedName>/);

  await app.open('again.xlsx', saved);
  assert.equal(await app.page.locator('.ic-filter-button--on').count(), 2);
  // saving without a change changes nothing
  assert.deepEqual(unzip(await app.save('again.xlsx')), p);
  await app.page.locator('.ic-filter-button').nth(2).click();
  await app.page.getByText('Show all of this column').click();
  assert.deepEqual(await hiddenRows(app), [3, 4, 5, 7]);
  await select(app, 1, 1);
  await app.page.keyboard.press('Control+Shift+L');
  assert.deepEqual(await hiddenRows(app), []);
  assert.equal(await app.page.locator('.ic-filter-button').count(), 0);
  const without = unzip(await app.save('again.xlsx'));
  assert.doesNotMatch(without['xl/worksheets/sheet1.xml'], /autoFilter|hidden="1"/);
  assert.doesNotMatch(without['xl/workbook.xml'], /_FilterDatabase/);
  await app.page.keyboard.press('Control+z');
  assert.deepEqual(await hiddenRows(app), [3, 4, 5, 7]);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('text is found and replaced on the sheet', async () => {
  const app = await newPage();
  await list(app);
  await select(app, 1, 1);
  await app.page.keyboard.press('Control+f');
  await app.page.keyboard.type('p');
  assert.equal(await app.page.locator('.sheet-shell .find-count').textContent(), '2 results');
  await app.page.keyboard.press('Enter');
  const at = () => app.page.evaluate(() => { const v = window.offsed.sheet().model.getSelectedView(); return [v.row, v.column]; });
  assert.deepEqual(await at(), [2, 1]);
  await app.page.keyboard.press('Enter'); // the keyboard stays in the bar
  assert.deepEqual(await at(), [3, 1]);
  await app.page.keyboard.press('Enter');
  assert.deepEqual(await at(), [2, 1]);
  await app.page.fill('.sheet-shell .find-r', 'b');
  await app.page.getByRole('button', { name: 'Replace all' }).click();
  assert.deepEqual((await column(app, 1)).slice(1, 3), ['bear', 'abble']);
  await app.page.keyboard.press('Escape');
  await app.page.keyboard.press('Control+z');
  assert.deepEqual((await column(app, 1)).slice(1, 3), ['Pear', 'apple']);
  assert.deepEqual(app.errors, []);
  await app.close();
});
