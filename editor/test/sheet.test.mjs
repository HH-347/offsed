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

// A small workbook with these cells on its first sheet
function workbook(cells, { props = '', styles = '', second = '' } = {}) {
  const main = 'http://schemas.openxmlformats.org/spreadsheetml/2006/main';
  const rel = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
  const pkg = 'http://schemas.openxmlformats.org/package/2006';
  const sheet = (rows) => `<worksheet xmlns="${main}"><sheetData>${rows}</sheetData></worksheet>`;
  return zip({
    '[Content_Types].xml': `<Types xmlns="${pkg}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>`,
    '_rels/.rels': `<Relationships xmlns="${pkg}/relationships"><Relationship Id="rId1" Type="${rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>`,
    'xl/workbook.xml': `<workbook xmlns="${main}" xmlns:r="${rel}">${props}<sheets><sheet name="Jan" sheetId="1" r:id="rId1"/><sheet name="Feb" sheetId="2" r:id="rId2"/></sheets></workbook>`,
    'xl/_rels/workbook.xml.rels': `<Relationships xmlns="${pkg}/relationships"><Relationship Id="rId1" Type="${rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="${rel}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="${rel}/styles" Target="styles.xml"/></Relationships>`,
    'xl/styles.xml': `<styleSheet xmlns="${main}"><numFmts count="1"><numFmt numFmtId="170" formatCode="yyyy&quot;年&quot;m&quot;月&quot;d&quot;日&quot;"/></numFmts><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="2"><xf/><xf numFmtId="170" applyNumberFormat="1"/></cellXfs>${styles}</styleSheet>`,
    'xl/worksheets/sheet1.xml': sheet(cells),
    'xl/worksheets/sheet2.xml': sheet(second),
  });
}

test('results are those of Excel, also where only the file has them', async () => {
  const app = await newPage();
  const bytes = workbook(
    '<row r="1"><c r="A1" s="1"><v>44918</v></c><c r="B1"><f>[1]Prices!B2</f><v>10</v></c><c r="C1"><f>B1*3</f><v>30</v></c><c r="D1"><f>IFERROR(MYTAX(A2),0)</f><v>7.5</v></c></row><row r="2"><c r="A2"><v>2</v></c><c r="B2"><v>5</v></c></row><row r="3"><c r="A3"><v>2</v></c><c r="B3"><v>6</v></c></row>',
    { props: '<workbookPr date1904="1"/>', second: '<row r="2"><c r="B2"><v>100</v></c></row>' },
  );
  await app.open('book.xlsx', bytes);
  assert.equal(await show(app, 1, 1), '2026年12月24日');
  assert.deepEqual([await show(app, 1, 2), await show(app, 1, 3), await show(app, 1, 4)], ['10', '30', '7.5']);
  for (const [row, formula] of [[5, '=SUM((A2:A3=2)*B2:B3)'], [6, '=SUM(Jan:Feb!B2)'], [7, '=TEXT(A1,"m/d")'], [8, '=B1+1']]) {
    await select(app, row, 1);
    await app.page.keyboard.type(formula);
    await app.page.keyboard.press('Enter');
  }
  assert.deepEqual([await show(app, 5, 1), await show(app, 6, 1), await show(app, 7, 1), await show(app, 8, 1)], ['11', '105', '12/24', '11']);
  // negative numbers in red, as the number format says
  const red = await app.page.evaluate(() => {
    const { model } = window.offsed.sheet();
    model.setUserInput(0, 9, 1, '-5');
    model.updateRangeStyle({ sheet: 0, row: 9, column: 1, width: 1, height: 1 }, 'num_fmt', '0.0;[Red]-0.0');
    const cell = model.getFormattedCell(0, 9, 1);
    model.undo();
    model.undo();
    return cell;
  });
  assert.deepEqual(red, { text: '-5.0', color: '#FF0000' });
  const saved = await app.save('book.xlsx');
  const now = unzip(saved);
  const sheet = now['xl/worksheets/sheet1.xml'];
  assert.equal(cell(sheet, 'B1'), '<c r="B1"><f>[1]Prices!B2</f><v>10</v></c>');
  assert.equal(cell(sheet, 'D1'), '<c r="D1"><f>IFERROR(MYTAX(A2),0)</f><v>7.5</v></c>');
  // without the mark Excel would only look at one row
  assert.match(cell(sheet, 'A5'), /^<c r="A5" cm="1"><f t="array" ref="A5">SUM\(\(A2:A3=2\)\*B2:B3\)<\/f><v>11<\/v><\/c>$/);
  assert.match(now['xl/metadata.xml'], /XLDAPR/);
  assert.equal(cell(sheet, 'A6'), '<c r="A6"><f>SUM(Jan:Feb!B2)</f><v>105</v></c>');
  // it is still so when the file is opened again
  await app.open('again.xlsx', saved);
  assert.deepEqual([await show(app, 1, 2), await show(app, 1, 3), await show(app, 1, 4)], ['10', '30', '7.5']);
  // what the file has is only right for what it was worked out from
  await select(app, 2, 1);
  await app.page.keyboard.type('3');
  await app.page.keyboard.press('Enter');
  assert.deepEqual([await show(app, 1, 2), await show(app, 1, 4)], ['10', '0']);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a range gets a name, and the name can be changed', async () => {
  const app = await newPage();
  await app.open('book.xlsx', workbook('<row r="1"><c r="A1"><v>2</v></c></row><row r="2"><c r="A2"><v>3</v></c></row>'));
  const names = () => app.page.evaluate(() => window.offsed.sheet().model.getDefinedNameList().map((n) => [n.name, n.formula, n.scope ?? null]));
  await app.page.evaluate(() => { const s = window.offsed.sheet(); s.model.setSelectedCell(1, 1); s.model.setSelectedRange(1, 1, 2, 1); s.refresh(); });
  await app.page.locator('.ic-formula-bar-address button').click();
  await app.page.getByText('Manage Named Ranges').click();
  await app.page.getByRole('button', { name: 'Add new' }).click();
  await app.page.getByPlaceholder('Enter range name').fill('Prices');
  await app.page.getByRole('button', { name: 'Apply changes' }).click();
  assert.deepEqual(await names(), [['Prices', 'Jan!$A$1:$A$2', null]]);
  await app.page.locator('.ic-named-ranges-list-item').first().hover();
  await app.page.getByRole('button', { name: 'Edit Range' }).click();
  await app.page.getByPlaceholder('Enter range name').fill('Costs');
  await app.page.getByRole('button', { name: 'Apply changes' }).click();
  assert.deepEqual(await names(), [['Costs', 'Jan!$A$1:$A$2', null]]);
  await select(app, 4, 1);
  await app.page.keyboard.type('=SUM(Costs)');
  await app.page.keyboard.press('Enter');
  assert.equal(await show(app, 4, 1), '5');
  const now = unzip(await app.save('book.xlsx'));
  assert.match(now['xl/workbook.xml'], /<definedName name="Costs">Jan!\$A\$1:\$A\$2<\/definedName>/);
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

test('a new workbook takes what people type', async () => {
  const app = await newPage({ locale: 'en-US', context: { timezoneId: 'Asia/Singapore' } });
  await app.page.click('.home-actions button >> nth=1');
  await app.page.waitForSelector('.sheet canvas');
  assert.equal(await app.page.evaluate(() => window.offsed.sheet().model.canUndo()), false);
  const rows = [
    ['5 Jan 2026', '5-Jan-26', 46027], ['5/1/2026', '5/1/2026', 46027], ['2026年1月5日', '2026年1月5日', 46027],
    ['30.34%', '30.34%', 0.3034], ['(1,234)', '-1,234', -1234], ['9:30', '9:30', 0.395833333333333], ["'001", '001', '001'],
    ['1/1/1900', '1/1/1900', 1], ['=COUNTIF(A1:A7,">30%")', '5', 5], ['=LEFT("张三138",LENB("张三138")-LEN("张三138"))', '张三', '张三'],
  ];
  await select(app, 1, 1);
  for (const [typed] of rows) {
    await app.page.keyboard.type(typed);
    await app.page.keyboard.press('Enter');
  }
  assert.deepEqual(await column(app, 1, rows.length), rows.map((r) => r[1]));
  const p = unzip(await app.save('Untitled.xlsx'));
  const strings = [...(p['xl/sharedStrings.xml'] || '').matchAll(/<si>.*?<t[^>]*>(.*?)<\/t>.*?<\/si>/gs)].map((m) => m[1]);
  rows.forEach(([typed, , value], i) => {
    const c = cell(p['xl/worksheets/sheet1.xml'], `A${i + 1}`);
    const v = c.match(/<v>(.*?)<\/v>/)?.[1];
    const found = /t="s"/.test(c) ? strings[Number(v)] : /t="str"/.test(c) ? v : Number(v);
    if (typeof value === 'number') assert.ok(Math.abs(found - value) < 1e-9, `${typed}: ${c}`);
    else assert.equal(found, value, `${typed}: ${c}`);
  });
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('nothing goes wrong when typing is faster than the computer', async () => {
  const app = await newPage();
  await app.open('book.xlsx', file('workbook.xlsx'));
  await select(app, 40, 1);
  await app.page.keyboard.type('=1');
  // Key after key without a pause for anything that was put off
  await app.page.evaluate(async () => {
    const box = document.activeElement;
    const write = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set;
    for (let i = 0; i < 80; i++) {
      write.call(box, `${box.value}+1`);
      box.dispatchEvent(new Event('input', { bubbles: true }));
      await null;
    }
  });
  await app.page.keyboard.press('Enter');
  assert.deepEqual(app.errors, []);
  assert.equal(await show(app, 40, 1), '81');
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
  // a total of the rows that are shown
  await select(app, 10, 2);
  await app.page.keyboard.type('=SUBTOTAL(9,B2:B7)');
  await app.page.keyboard.press('Enter');
  const total = () => show(app, 10, 2);
  assert.equal(await total(), '155');
  await select(app, 3, 2);
  await app.page.click('[aria-label="Filter (Ctrl+Shift+L)"]');
  assert.equal(await app.page.locator('.ic-filter-button').count(), 4);
  // only the Pear and the Fig
  await app.page.locator('.ic-filter-button').first().click();
  await app.page.getByLabel('All', { exact: true }).uncheck();
  await app.page.locator('.ic-filter-item', { hasText: 'Pear' }).click();
  await app.page.locator('.ic-filter-item', { hasText: 'Fig' }).click();
  await app.page.click('.ic-filter-ok');
  assert.deepEqual(await hiddenRows(app), [3, 4, 5, 7]);
  assert.equal(await total(), '130');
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
  assert.equal(await total(), '30');
  // saving without a change changes nothing
  assert.deepEqual(unzip(await app.save('again.xlsx')), p);
  await app.page.locator('.ic-filter-button').nth(2).click();
  await app.page.getByText('Show all of this column').click();
  assert.deepEqual(await hiddenRows(app), [3, 4, 5, 7]);
  assert.equal(await total(), '130');
  await select(app, 1, 1);
  await app.page.keyboard.press('Control+Shift+L');
  assert.deepEqual(await hiddenRows(app), []);
  assert.equal(await total(), '155');
  assert.equal(await app.page.locator('.ic-filter-button').count(), 0);
  const without = unzip(await app.save('again.xlsx'));
  assert.doesNotMatch(without['xl/worksheets/sheet1.xml'], /autoFilter|hidden="1"/);
  assert.doesNotMatch(without['xl/workbook.xml'], /_FilterDatabase/);
  await app.page.keyboard.press('Control+z');
  assert.deepEqual(await hiddenRows(app), [3, 4, 5, 7]);
  assert.deepEqual(app.errors, []);
  await app.close();
});

// selects cells: row and column of the first and of the last one
const range = (app, r1, c1, r2, c2) => app.page.evaluate((r) => {
  const s = window.offsed.sheet();
  s.model.setSelectedCell(r[0], r[1]);
  s.model.setSelectedRange(...r);
  s.refresh();
  s.focus();
}, [r1, c1, r2, c2]);

test('what a filter hides is not changed', async () => {
  const app = await newPage({ context: { permissions: ['clipboard-read', 'clipboard-write'] } });
  await app.page.click('.home-actions button >> nth=1');
  await app.page.waitForSelector('.sheet canvas');
  await app.page.evaluate(() => {
    const s = window.offsed.sheet();
    [['Name', 'City'], ['Ann', 'Oslo'], ['Bob', 'Rome'], ['Cid', 'Oslo'], ['Dan', 'Rome']]
      .forEach((row, r) => row.forEach((v, c) => s.model.setUserInput(0, r + 1, c + 1, v)));
    s.model.setSelectedCell(1, 1);
    s.refresh();
  });
  await app.page.click('[aria-label="Filter (Ctrl+Shift+L)"]');
  await app.page.locator('.ic-filter-button').nth(1).click();
  await app.page.locator('.ic-filter-item', { hasText: 'Oslo' }).click();
  await app.page.click('.ic-filter-ok');
  const press = (k) => app.page.keyboard.press(k);
  await range(app, 3, 1, 5, 2);
  await press('Control+c');
  assert.equal(await app.page.evaluate(() => navigator.clipboard.readText()), 'Bob\tRome\nDan\tRome');
  await select(app, 10, 1);
  await press('Control+v');
  await app.page.waitForFunction(() => window.offsed.sheet().model.getFormattedCellValue(0, 11, 1) === 'Dan');
  assert.deepEqual([await show(app, 10, 1), await show(app, 12, 1)], ['Bob', '']);
  await press('Control+z');
  await range(app, 3, 1, 5, 2);
  await press('Delete');
  assert.deepEqual(await column(app, 1, 5), ['Name', 'Ann', '', 'Cid', '']);
  await press('Control+z');
  assert.deepEqual(await column(app, 1, 5), ['Name', 'Ann', 'Bob', 'Cid', 'Dan']);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('merging asks before it drops anything, and percentages are typed as such', async () => {
  const app = await newPage();
  await app.page.click('.home-actions button >> nth=1');
  await app.page.waitForSelector('.sheet canvas');
  await app.page.evaluate(() => { const { model } = window.offsed.sheet(); ['a', 'b', 'c'].forEach((v, i) => model.setUserInput(0, 1, i + 1, v)); });
  const merged = () => app.page.evaluate(() => window.offsed.sheet().model.getMergedCells(0).length);
  const row = () => app.page.evaluate(() => [1, 2, 3].map((c) => window.offsed.sheet().model.getFormattedCellValue(0, 1, c)));
  const merge = async () => {
    await app.page.click('[aria-label="Merge cells"]');
    await app.page.getByText('Merge cells', { exact: true }).last().click();
  };
  await range(app, 1, 1, 1, 3);
  await merge();
  const box = app.page.locator('.ic-modal-dialog');
  assert.match(await box.innerText(), /What is in 2 more will be lost/);
  await box.locator('button', { hasText: 'Cancel' }).click();
  assert.deepEqual([await merged(), await row()], [0, ['a', 'b', 'c']]);
  await merge();
  await box.locator('button', { hasText: 'Merge cells' }).click();
  assert.deepEqual([await merged(), await row()], [1, ['a', '', '']]);
  await app.page.evaluate(() => window.offsed.sheet().focus());
  await app.page.keyboard.press('Control+z');
  assert.deepEqual([await merged(), await row()], [0, ['a', 'b', 'c']]);

  await app.page.evaluate(() => window.offsed.sheet().model.updateRangeStyle({ sheet: 0, row: 5, column: 1, width: 1, height: 1 }, 'num_fmt', '0%'));
  await select(app, 5, 1);
  await app.page.keyboard.type('15');
  await app.page.keyboard.press('Enter');
  assert.equal(await show(app, 5, 1), '15%');
  await select(app, 5, 1);
  assert.equal(await app.page.evaluate(() => window.offsed.sheet().model.getCellContent(0, 5, 1)), '15%');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a column becomes wide enough for a long number, unless it was given a width', async () => {
  const app = await newPage();
  await app.page.click('.home-actions button >> nth=1');
  await app.page.waitForSelector('.sheet canvas');
  const width = (c) => app.page.evaluate((n) => window.offsed.sheet().model.getColumnWidth(0, n), c);
  const type = async (r, c, text) => {
    await select(app, r, c);
    await app.page.keyboard.type(text);
    await app.page.keyboard.press('Enter');
    await app.page.evaluate(() => new Promise((done) => { requestAnimationFrame(() => requestAnimationFrame(done)); }));
  };
  const usual = await width(1);
  await type(1, 1, '$1,234,567,890.55');
  await type(1, 2, 'a text that is a good deal longer than the column');
  await type(1, 3, '1234567890.55');
  assert.ok(await width(1) > usual);
  assert.equal(await width(2), usual);
  // in one step with what was typed
  await app.page.keyboard.press('Control+z');
  await app.page.keyboard.press('Control+z');
  await app.page.keyboard.press('Control+z');
  assert.deepEqual([await width(1), await show(app, 1, 1)], [usual, '']);
  await app.page.evaluate(() => window.offsed.sheet().model.setColumnsWidth(0, 1, 1, 40));
  await type(1, 1, '$1,234,567,890.55');
  assert.equal(await width(1), 40);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('the traces of a filter that was taken off before stay as they are', async () => {
  const app = await newPage();
  // Excel leaves the order of the last sorting, and the hidden name
  const sort = '<sortState ref="A2:G21"><sortCondition ref="C2:C21"/></sortState>';
  const bytes = patch(file('workbook.xlsx'), 'xl/worksheets/sheet1.xml', (x) => x.replace('<autoFilter ref="A1:G21"/>', sort));
  await app.open('book.xlsx', bytes);
  await select(app, 40, 1);
  await app.page.keyboard.type('x');
  const now = unzip(await app.save('book.xlsx'));
  assert.ok(now['xl/worksheets/sheet1.xml'].includes(sort));
  assert.match(now['xl/workbook.xml'], /<definedName name="_xlnm\._FilterDatabase" localSheetId="0" hidden="1">Sales!\$A\$1:\$G\$21</);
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

// ---- CSV and paper

test('a CSV file opens with its text intact and is saved the way it was', async () => {
  const app = await newPage({ context: { timezoneId: 'Asia/Singapore' } });
  const csv = '编号,姓名,价格,日期,备注\r\n00123,李明,3.10,23/12/2026,"a, ""b"""\r\n110101199003078888,陈一,"1,234.50",,=1+1\r\n\r\n7,x,1e3,2026-12-23,+65 6123 4567\r\n';
  const { encode, decode } = await import('../src/csv.js');
  const gbk = encode(csv, { encoding: 'gb18030' });
  await app.open('list.csv', gbk);
  assert.equal(await show(app, 2, 1), '00123');
  assert.equal(await show(app, 3, 1), '110101199003078888');
  assert.equal(await show(app, 2, 5), 'a, "b"');
  assert.equal(await show(app, 3, 5), '=1+1');
  assert.equal(await show(app, 5, 5), '+65 6123 4567');
  assert.equal(await app.page.evaluate(() => window.offsed.sheet().dirty), false);
  assert.equal(await app.page.evaluate(() => window.offsed.sheet().model.canUndo()), false);
  // without a change it is the same, byte for byte
  assert.deepEqual(await app.save('list.csv'), gbk);
  await select(app, 5, 2);
  await app.page.keyboard.type('王芳');
  const now = decode(await app.save('list.csv'));
  assert.equal(now.encoding, 'gb18030');
  assert.equal(now.text, csv.replace('7,x,', '7,王芳,'));
  // with formats and formulas it goes into a workbook
  await app.page.evaluate(() => window.offsed.sheet().model.setUserInput(0, 6, 3, '=C2+C3'));
  const book = unzip(await app.saveAs('list.xlsx'));
  assert.match(cell(book['xl/worksheets/sheet1.xml'], 'C6'), /<f>C2\+C3<\/f><v>1237.6<\/v>/);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a sheet can be saved as CSV', async () => {
  const app = await newPage();
  await list(app);
  const text = new TextDecoder('utf-8', { ignoreBOM: true }).decode(await app.saveAs('list.csv'));
  assert.equal(text, '\ufeffName,Amount,Day,Double\r\nPear,30,2026-12-23,60\r\napple,5,2026-01-01,10\r\n李明,12,2026-12-23,24\r\n,7,2026-03-19,14\r\nFig,100,2026-03-20,200\r\n陈一,1,2026-12-23,2\r\n');
  await app.close();
});

test('a sheet is laid out for paper: areas, titles, wide tables, numbers that do not fit', async () => {
  const app = await newPage();
  await app.page.evaluate(() => { window.print = () => { window.__print = document.getElementById('print').cloneNode(true); window.__css = [...document.querySelectorAll('style')].at(-1).textContent; window.dispatchEvent(new Event('afterprint')); }; });
  await app.open('book.xlsx', file('workbook.xlsx'));
  await app.page.keyboard.press('Control+p');
  await app.page.click('.dialog .btn.primary');
  await app.page.waitForFunction(() => window.__print);
  const got = await app.page.evaluate(() => ({ tables: window.__print.querySelectorAll('table').length, head: window.__print.querySelector('thead').textContent, rows: window.__print.querySelectorAll('tbody tr').length, css: window.__css, left: !!document.getElementById('print') }));
  assert.equal(got.tables, 1);
  assert.equal(got.head, 'IDItemQtyPriceTotalWhenWho');
  assert.equal(got.rows, 22); // up to row 24, without the title and a hidden row
  assert.match(got.css, /@page \{ size: 297mm 210mm/);
  assert.match(got.css, /@top-center \{ content: "header"/);
  assert.equal(got.left, false);

  // not shrunk: the columns that do not fit go on other pages
  await app.page.click('[aria-label="Home"]');
  await app.page.click('.home-actions button >> nth=1');
  await app.page.waitForSelector('.sheet canvas');
  await app.page.evaluate(() => {
    const s = window.offsed.sheet();
    for (let c = 1; c <= 20; c++) s.model.setUserInput(0, 1, c, `Column ${c}`);
    s.model.setUserInput(0, 2, 1, '1234567890123');
    s.model.setColumnsWidth(0, 1, 1, 40);
    s.refresh();
    window.__print = null;
  });
  await app.page.keyboard.press('Control+p');
  await app.page.getByLabel('Shrink to one page wide').uncheck();
  await app.page.selectOption('.dialog select >> nth=1', '0');
  await app.page.click('.dialog .btn.primary');
  await app.page.waitForFunction(() => window.__print);
  const wide = await app.page.evaluate(() => ({ tables: window.__print.querySelectorAll('table').length, cells: [...window.__print.querySelectorAll('tr:first-child td')].map((x) => x.textContent), first: window.__print.querySelector('tr:nth-child(2) td').textContent }));
  assert.ok(wide.tables >= 2);
  assert.deepEqual(wide.cells, Array.from({ length: 20 }, (_, i) => `Column ${i + 1}`));
  assert.match(wide.first, /^#+$/);
  assert.deepEqual(app.errors, []);
  await app.close();
});
