// Word: pages, headers and footers, page setup, forms, and printing.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { newPage, shutdown, unzip, zip } from './helpers.mjs';

after(shutdown);

// ---- small documents, written out
const p = (text, ppr = '', rpr = '') => `<w:p>${ppr && `<w:pPr>${ppr}</w:pPr>`}<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r></w:p>`;
const A4 = '<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="851" w:footer="992" w:gutter="0"/>';
const LYING = '<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="851" w:footer="992" w:gutter="0"/>';
const NS = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"';
const X = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n';
const OX = 'application/vnd.openxmlformats-officedocument.wordprocessingml';
function docx(body, { sect = A4, parts = {}, settings = '' } = {}) {
  const side = Object.keys(parts); // header1.xml: its content; footnotes.xml too
  const rel = (id, type, target) => `<Relationship Id="${id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/${type}" Target="${target}"/>`;
  const kind = (n) => (n.startsWith('header') ? ['hdr', 'header'] : n.startsWith('footer') ? ['ftr', 'footer'] : [n.slice(0, -4), n.slice(0, -4)]);
  return zip({
    '[Content_Types].xml': `${X}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="${OX}.document.main+xml"/><Override PartName="/word/settings.xml" ContentType="${OX}.settings+xml"/>${side.map((n) => `<Override PartName="/word/${n}" ContentType="${OX}.${kind(n)[1]}+xml"/>`).join('')}</Types>`,
    '_rels/.rels': `${X}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${rel('rId1', 'officeDocument', 'word/document.xml')}</Relationships>`,
    'word/_rels/document.xml.rels': `${X}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${rel('rId1', 'settings', 'settings.xml')}${side.map((n, i) => rel(`rId${i + 2}`, kind(n)[1], n)).join('')}</Relationships>`,
    'word/settings.xml': `${X}<w:settings ${NS}>${settings}<w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>`,
    'word/document.xml': `${X}<w:document ${NS}><w:body>${body}<w:sectPr>${side.filter((n) => !n.includes('notes')).map((n) => [n, side.indexOf(n)]).map(([n, i]) => `<w:${kind(n)[1]}Reference w:type="default" r:id="rId${i + 2}"/>`).join('')}${sect}</w:sectPr></w:body></w:document>`,
    ...Object.fromEntries(side.map((n) => [`word/${n}`, `${X}<w:${kind(n)[0]} ${NS}>${parts[n]}</w:${kind(n)[0]}>`])),
  });
}
const lines = (n, more = '') => Array.from({ length: n }, (_, i) => p(`Paragraph ${i + 1}. ${more}`)).join('');
const xml = (bytes, name = 'word/document.xml') => unzip(bytes)[name];
const said = (x) => [...x.matchAll(/<w:p[ >].*?<\/w:p>|<w:p\/>/gs)].map((m) => [...m[0].matchAll(/<w:t(?: [^>]*)?>(.*?)<\/w:t>/gs)].map((t) => t[1]).join(''));

// ---- what is on the screen
// The pages are worked out a moment after a change.
async function settled(app) {
  const look = () => app.page.evaluate(() => [document.querySelector('.page')?.style.height, document.getElementById('pages')?.textContent, ...[...document.querySelectorAll('.gap, .pushed, .leaf .raw')].map((e) => e.style.cssText + e.textContent)].join());
  await app.page.waitForTimeout(350);
  for (let was = await look(); ;) {
    await app.page.waitForTimeout(150);
    const now = await look();
    if (now === was) return;
    was = now;
  }
}
const pages = (app) => app.page.locator('#pages').innerText();
// Every line of text lies between the margins of one sheet. Gives what does not.
const outside = (app) => app.page.evaluate(() => {
  const zoom = Number(getComputedStyle(document.querySelector('.page')).zoom) || 1;
  const sheets = [...document.querySelectorAll('.leaf')].map((l) => l.getBoundingClientRect());
  const page = document.querySelector('.page').getBoundingClientRect();
  const margin = 96 * zoom - 1.5; // 1440 twips
  const bad = [];
  if (Math.abs(sheets.at(-1).bottom - page.bottom) > 1) bad.push('the page is not as high as its sheets');
  for (const el of document.querySelectorAll('#doc p')) {
    if (el.closest('.gap')) continue;
    const r = document.createRange();
    r.selectNodeContents(el);
    for (const q of r.getClientRects()) {
      if (!q.width) continue;
      const s = sheets.find((b) => q.top >= b.top && q.top < b.bottom);
      if (!s || q.top < s.top + margin || q.bottom > s.bottom - margin + 3) bad.push(`${el.textContent.slice(0, 20)} ${Math.round(q.top)}-${Math.round(q.bottom)} in ${s && Math.round(s.top)}-${s && Math.round(s.bottom)}`);
    }
  }
  return bad.slice(0, 5);
});
const type = async (app, text) => { await app.page.keyboard.type(text); };
async function printed(app) {
  await app.page.evaluate(() => {
    window.print = () => {
      window.__paper = [...document.querySelectorAll('#print .paper')].map((s) => {
        const box = s.getBoundingClientRect();
        // what of the text can be seen in the window of the page
        const w = s.querySelector('.window')?.getBoundingClientRect();
        const seen = [...s.querySelectorAll('.window p')].filter((q) => { const r = document.createRange(); r.selectNodeContents(q); const b = r.getBoundingClientRect(); return b.height && b.bottom > w.top + 4 && b.top < w.bottom - 4; }).map((q) => q.textContent);
        return { w: Math.round(box.width), h: Math.round(box.height), text: seen, header: s.querySelector('.hf.header')?.textContent, footer: s.querySelector('.hf.footer')?.textContent, again: [...s.querySelectorAll('tr.again')].map((r) => r.textContent), notes: [...s.querySelectorAll('.notes p')].map((q) => q.textContent) };
      });
    };
  });
  await app.page.emulateMedia({ media: 'print' });
  await app.page.keyboard.press('Control+p');
  await app.page.waitForFunction(() => window.__paper);
  const out = await app.page.evaluate(() => { const q = window.__paper; window.__paper = null; return q; });
  await app.page.emulateMedia({ media: null });
  await app.page.waitForTimeout(450);
  await app.page.keyboard.press('Shift');
  await app.page.waitForFunction(() => !document.getElementById('print'));
  return out;
}

test('the text goes over to the next page where one is full, also after typing', async () => {
  const app = await newPage();
  await app.open('a.docx', docx(lines(150, 'Some words that make the line a little longer than the page is wide, so that there are two of them.')));
  await settled(app);
  const first = await pages(app);
  assert.match(first, /^Page 1 of [56]$/);
  assert.deepEqual(await outside(app), []);
  // more text at the top moves everything
  await app.page.locator('#doc p').first().click();
  await app.page.keyboard.press('Home');
  for (let i = 0; i < 12; i++) await app.page.keyboard.press('Enter');
  await settled(app);
  assert.deepEqual(await outside(app), []);
  // after a page break the text begins at the top of the next page
  await app.page.keyboard.press('Control+Enter');
  await settled(app);
  const top = await app.page.evaluate(() => {
    const r = document.createRange();
    r.selectNode([...document.querySelectorAll('#doc p')].find((e) => /^Paragraph 1\./.test(e.textContent)).lastChild);
    return Math.round(r.getBoundingClientRect().top - document.querySelectorAll('.leaf')[1].getBoundingClientRect().top);
  });
  assert.ok(Math.abs(top - 96) < 4, `${top}`);
  assert.deepEqual(await outside(app), []);
  for (let i = 0; i < 13; i++) await app.page.keyboard.press('Control+z');
  await settled(app);
  assert.equal(await app.page.locator('#doc p').first().innerText(), 'Paragraph 1. Some words that make the line a little longer than the page is wide, so that there are two of them.');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('headers and footers: page numbers, changing one, a new one', async () => {
  const app = await newPage();
  const bytes = docx(lines(180), { parts: { 'header1.xml': p('Old header', '<w:jc w:val="right"/>', '<w:b/>') } });
  await app.open('a.docx', bytes);
  await settled(app);
  const heads = () => app.page.$$eval('.leaf', (l) => l.map((s) => [s.querySelector('.header')?.textContent ?? '', s.querySelector('.footer')?.textContent ?? ''].join('|')));
  assert.deepEqual(await heads(), ['Old header|', 'Old header|', 'Old header|']);
  assert.equal(await app.page.evaluate(() => window.offsed.dirty()), false);
  // two clicks in the margin at the top
  const leaf = await app.page.locator('.leaf').first().boundingBox();
  await app.page.mouse.dblclick(leaf.x + leaf.width / 2, leaf.y + 62);
  await app.page.waitForSelector('.side-edit .ProseMirror, .side-edit.ProseMirror');
  await type(app, ', page ');
  await app.page.click('.side-bar >> text=Page number');
  await app.page.click('.side-bar >> text=Done');
  await settled(app);
  assert.deepEqual(await heads(), ['Old header, page 1|', 'Old header, page 2|', 'Old header, page 3|']);
  assert.equal(await app.page.evaluate(() => window.offsed.dirty()), true);
  // and at the bottom of the first page, where there is none yet
  await app.page.evaluate(() => { document.getElementById('desk').scrollTop = 500; });
  const low = await app.page.locator('.leaf').first().boundingBox();
  await app.page.mouse.dblclick(low.x + low.width / 2, low.y + low.height - 60);
  await app.page.waitForSelector('.side-edit');
  await app.page.click('.side-bar >> text=Number of pages');
  await type(app, ' pages');
  // a click in the text ends it
  await app.page.locator('#doc p').nth(12).click();
  await settled(app);
  assert.equal(await app.page.locator('.side-edit').count(), 0);
  assert.deepEqual(await heads(), [1, 2, 3].map((n) => `Old header, page ${n}|3 pages`));
  assert.deepEqual(await outside(app), []);
  const saved = await app.save('a.docx');
  const parts = unzip(saved);
  assert.match(parts['word/header1.xml'], /<w:jc w:val="right"\/>.*<w:b\/>.*Old header, page .*<w:instrText[^>]*> PAGE <\/w:instrText>/s);
  const foot = Object.keys(parts).find((n) => /^word\/footer/.test(n));
  assert.match(parts[foot], /<w:instrText[^>]*> NUMPAGES <\/w:instrText>.* pages/s);
  assert.match(parts['[Content_Types].xml'], new RegExp(`/${foot}" ContentType="${OX.replaceAll('.', '\\.')}\\.footer\\+xml"`));
  assert.match(parts['word/document.xml'], /<w:sectPr><w:headerReference w:type="default" r:id="rId2"\/><w:footerReference w:type="default" r:id="(rId\d+)"\/>/);
  assert.deepEqual(said(parts['word/document.xml']), said(xml(bytes)));
  // it is there when the file is opened again
  assert.equal(await app.page.evaluate(() => window.offsed.dirty()), false);
  // (the message about it is a small one)
  assert.ok((await app.page.locator('#toast').boundingBox()).height < 60);
  await app.open('a.docx');
  await settled(app);
  assert.deepEqual(await heads(), [1, 2, 3].map((n) => `Old header, page ${n}|3 pages`));
  const paper = await printed(app);
  assert.deepEqual(paper.map((s) => `${s.header}|${s.footer}`), [1, 2, 3].map((n) => `Old header, page ${n}|3 pages`));
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('one that was opened but left empty is not added', async () => {
  const app = await newPage();
  await app.open('a.docx', docx(lines(3)));
  await app.page.click('[aria-label="Header and footer"]');
  await app.page.waitForSelector('.side-edit');
  await app.page.click('.side-bar >> text=Done');
  assert.equal(await app.page.evaluate(() => window.offsed.dirty()), false);
  await app.page.locator('#doc p').first().click();
  await type(app, 'x');
  assert.ok(!Object.keys(unzip(await app.save('a.docx'))).some((n) => /header|footer/.test(n)));
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('paper, direction and margins; a section with another size keeps it', async () => {
  const app = await newPage({ locale: 'en-GB' });
  const turn = `<w:p><w:pPr><w:sectPr>${LYING}</w:sectPr></w:pPr><w:r><w:t>The end of the wide part</w:t></w:r></w:p>`;
  await app.open('a.docx', docx(lines(3) + turn + lines(100)));
  await settled(app);
  const sizes = () => app.page.$$eval('.leaf', (l) => l.map((s) => `${Math.round(s.offsetWidth)}x${Math.round(s.offsetHeight)}`));
  assert.deepEqual(await sizes(), ['1123x794', '794x1123', '794x1123']);
  assert.deepEqual(await outside(app), []);
  // the text of each part is as wide as its page lets it be
  const wide = await app.page.$$eval('#doc p', (ps) => [ps[0], ps[10]].map((e) => Math.round(e.offsetWidth)));
  assert.deepEqual(wide, [931, 554]);
  // the part with the narrow pages: other margins, another paper
  await app.page.evaluate(() => { document.getElementById('desk').scrollTop = 1200; });
  await app.page.locator('#doc p').nth(20).click();
  await app.page.click('[aria-label="Page setup"]');
  assert.equal(await app.page.locator('.dialog select').first().locator('option:checked').innerText(), 'A4');
  await app.page.locator('.dialog select').first().selectOption({ label: 'A5' });
  for (const [k, v] of [['Top', '1.5'], ['Bottom', '1.5'], ['Left', '1'], ['Right', '1']]) await app.page.fill(`[aria-label="Margins: ${k}"]`, v);
  await app.page.click('.dialog >> text=OK');
  await settled(app);
  const now = await sizes();
  assert.equal(now[0], '1123x794');
  assert.ok(now.length > 3 && now.slice(1).every((s) => s === '559x794'), now.join());
  const x = xml(await app.save('a.docx'));
  assert.match(x, /<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"\/><w:pgMar w:top="850" w:right="567" w:bottom="850" w:left="567" w:header="851"/);
  assert.match(x, /<w:pgSz w:w="8391" w:h="11906"\/><w:pgMar w:top="850" w:right="567" w:bottom="850" w:left="567" w:header="851"[^>]*\/><\/w:sectPr><\/w:body>/);
  assert.equal(x.match(/<w:sectPr>/g).length, 2);
  // each prints on its own paper
  const paper = await printed(app);
  assert.deepEqual([paper[0], paper[1]].map((s) => `${s.w}x${s.h}`), ['1123x794', '559x794']);
  assert.deepEqual(app.errors, []);
  await app.close();
});

const sdt = (pr, inner) => `<w:sdt><w:sdtPr>${pr}</w:sdtPr><w:sdtContent>${inner}</w:sdtContent></w:sdt>`;
const run = (text, rpr = '') => `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
const HINT = '<w:rStyle w:val="PlaceholderText"/>';
const old = (data, instr, result = '') => `<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="F"/><w:enabled/>${data}</w:ffData></w:fldChar></w:r><w:bookmarkStart w:id="7" w:name="F"/><w:r><w:instrText xml:space="preserve"> ${instr} </w:instrText></w:r>${result}<w:r><w:fldChar w:fldCharType="end"/></w:r><w:bookmarkEnd w:id="7"/>`;
const FORM = [
  `<w:p>${run('Name: ')}${sdt('<w:alias w:val="Your name"/><w:showingPlcHdr/><w:text/>', run('Click here', HINT))}${run('.')}</w:p>`,
  `<w:p>${run('Fruit: ')}${sdt('<w:dropDownList><w:listItem w:displayText="Apple" w:value="a"/><w:listItem w:displayText="Pear" w:value="p"/></w:dropDownList>', run('Apple'))}</w:p>`,
  `<w:p>${run('Day: ')}${sdt('<w:date><w:dateFormat w:val="d MMMM yyyy"/><w:lid w:val="en-GB"/></w:date>', run('?'))}</w:p>`,
  `<w:p>${sdt('<w14:checkbox><w14:checked w14:val="0"/><w14:checkedState w14:val="2612" w14:font="MS Gothic"/><w14:uncheckedState w14:val="2610" w14:font="MS Gothic"/></w14:checkbox>', run('☐'))}${run(' yes')}</w:p>`,
  `<w:p>${old('<w:checkBox><w:sizeAuto/><w:default w:val="0"/></w:checkBox>', 'FORMCHECKBOX')}${run(' an old box')}</w:p>`,
  `<w:p>${run('Old: ')}${old('<w:textInput><w:maxLength w:val="5"/></w:textInput>', 'FORMTEXT', `<w:r><w:fldChar w:fldCharType="separate"/></w:r>${run('\u2002\u2002\u2002')}`)}</w:p>`,
].join('');

test('a form can be filled in', async () => {
  const app = await newPage();
  await app.open('form.docx', docx(FORM));
  const c = (i) => app.page.locator('#doc .control').nth(i);
  assert.equal(await app.page.locator('#doc .control').count(), 6);
  await c(0).click();
  await app.page.waitForSelector('.fill input');
  await type(app, 'Li & Ming');
  await app.page.keyboard.press('Tab'); // on to the next one
  await app.page.waitForSelector('.fill .menu-item');
  await app.page.click('.fill >> text=Pear');
  await c(2).click();
  await app.page.fill('.fill input[type=date]', '2026-12-23');
  await app.page.keyboard.press('Enter');
  await c(3).click();
  await c(4).click();
  await c(5).click();
  await type(app, 'abcdefgh'); // no longer than it may be
  await app.page.keyboard.press('Enter');
  assert.deepEqual(await app.page.$$eval('#doc p', (ps) => ps.map((q) => q.textContent)), ['Name: Li & Ming.', 'Fruit: Pear', 'Day: 23 December 2026', '☒ yes', '☒ an old box', 'Old: abcde']);
  // the last one can be taken back
  await app.page.keyboard.press('Control+z');
  assert.match(await c(5).innerText(), /^\s*$/);
  await app.page.keyboard.press('Control+y');
  const x = xml(await app.save('form.docx'));
  assert.match(x, /<w:alias w:val="Your name"\/><w:text\/><\/w:sdtPr><w:sdtContent><w:r><w:t xml:space="preserve">Li &amp; Ming<\/w:t>/);
  assert.match(x, /<\/w:dropDownList><\/w:sdtPr><w:sdtContent><w:r><w:t xml:space="preserve">Pear</);
  assert.match(x, /<w:date w:fullDate="2026-12-23T00:00:00Z">.*?23 December 2026/s);
  assert.match(x, /<w14:checked w14:val="1"\/>.*?☒/s);
  assert.match(x, /<w:checkBox><w:sizeAuto\/><w:default w:val="0"\/><w:checked\/><\/w:checkBox>.*?<w:bookmarkStart w:id="7" w:name="F"\/>/s);
  assert.match(x, /FORMTEXT.*?separate.*?<w:t xml:space="preserve">abcde<\/w:t>/s);
  assert.ok(!x.includes('showingPlcHdr'));
  // on paper there is no colour behind it, and it opens as it was filled in
  await app.open('form.docx');
  assert.equal(await c(0).innerText(), 'Li & Ming');
  assert.deepEqual((await printed(app))[0].text[0], 'Name: Li & Ming.');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('Enter in the last paragraph of a section leaves one section break', async () => {
  const app = await newPage();
  const end = `<w:p><w:pPr><w:jc w:val="center"/><w:sectPr>${LYING}</w:sectPr></w:pPr><w:r><w:t>one two</w:t></w:r></w:p>`;
  await app.open('a.docx', docx(p('before') + end + p('after')));
  await settled(app);
  await app.page.locator('#doc p').nth(1).click();
  await app.page.keyboard.press('Home');
  for (let i = 0; i < 3; i++) await app.page.keyboard.press('ArrowRight');
  await app.page.keyboard.press('Enter');
  await settled(app);
  const x = xml(await app.save('a.docx'));
  assert.deepEqual(said(x), ['before', 'one', ' two', 'after']);
  assert.equal(x.match(/<w:sectPr>/g).length, 2);
  assert.match(x, /<w:p><w:pPr><w:jc w:val="center"\/><\/w:pPr><w:r><w:t xml:space="preserve">one<.*?<w:p><w:pPr><w:jc w:val="center"\/><w:sectPr>.*?orient="landscape".*? two</s);
  assert.equal(await app.page.locator('.leaf').count(), 2);
  assert.deepEqual(app.errors, []);
  await app.close();
});

const cell = (text, w, more = '') => `<w:tc><w:tcPr><w:tcW w:w="${w}" w:type="dxa"/>${more}</w:tcPr>${text.split('\n').map((l) => p(l)).join('')}</w:tc>`;
const table = (rows, grid) => `<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="04A0"/></w:tblPr><w:tblGrid>${grid.map((w) => `<w:gridCol w:w="${w}"/>`).join('')}</w:tblGrid>${rows.join('')}</w:tbl>`;

test('a long table goes over pages with its heading row, on the screen and on paper', async () => {
  const app = await newPage();
  const rows = [
    `<w:tr><w:trPr><w:tblHeader/></w:trPr>${cell('Heading', 4000)}${cell('Second', 4000)}</w:tr>`,
    ...Array.from({ length: 70 }, (_, i) => `<w:tr>${cell(`r${i + 1}`, 4000)}${cell(i === 60 ? Array.from({ length: 85 }, (_x, k) => `line ${k + 1}`).join('\n') : 'x', 4000)}</w:tr>`),
  ];
  await app.open('t.docx', docx(table(rows, [4000, 4000]) + p('after the table')));
  await settled(app);
  assert.deepEqual(await outside(app), []);
  const paper = await printed(app);
  assert.equal(paper.length, 3);
  paper.slice(1).forEach((s) => assert.deepEqual(s.again, ['HeadingSecond']));
  // every row once, in order
  const all = paper.flatMap((s) => s.text);
  assert.deepEqual(all.filter((t) => /^r\d+$/.test(t)), Array.from({ length: 70 }, (_, i) => `r${i + 1}`));
  assert.deepEqual(all.filter((t) => /^line/.test(t)), Array.from({ length: 85 }, (_, i) => `line ${i + 1}`));
  assert.equal(all.at(-1), 'after the table');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a table whose rows begin and end in different places stays so when a cell is changed', async () => {
  const app = await newPage();
  const rows = [
    `<w:tr>${cell('a', 2000)}${cell('b', 2000)}${cell('c', 2000)}</w:tr>`,
    `<w:tr><w:trPr><w:gridBefore w:val="1"/><w:gridAfter w:val="1"/><w:wBefore w:w="2000" w:type="dxa"/><w:wAfter w:w="2000" w:type="dxa"/></w:trPr>${cell('d', 2000)}</w:tr>`,
    `<w:tr>${cell('e', 2000)}${cell('f', 2000)}</w:tr>`,
  ];
  const bytes = docx(table(rows, [2000, 2000, 2000]) + p('end'));
  await app.open('t.docx', bytes);
  const d = app.page.locator('#doc td', { hasText: 'd' });
  const b = app.page.locator('#doc td', { hasText: 'b' });
  assert.equal(Math.round((await d.boundingBox()).x), Math.round((await b.boundingBox()).x));
  await d.click();
  await app.page.keyboard.press('End');
  await type(app, '!');
  const body = (b) => /<w:body>.*<\/w:body>/s.exec(xml(b))[0];
  assert.equal(body(await app.save('t.docx')), body(bytes).replace('>d<', '>d!<'));
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('what is typed on an empty line looks the way the line says', async () => {
  const app = await newPage();
  await app.open('a.docx', docx(`${p('one')}<w:p><w:pPr><w:jc w:val="center"/><w:rPr><w:b/><w:sz w:val="44"/></w:rPr></w:pPr></w:p>${p('three')}`));
  const line = app.page.locator('#doc p').nth(1);
  assert.ok((await line.boundingBox()).height > 28);
  await line.click();
  await type(app, 'Title');
  assert.match(xml(await app.save('a.docx')), /<w:rPr><w:b\/><w:sz w:val="44"\/>(<w:szCs w:val="44"\/>)?<\/w:rPr><w:t xml:space="preserve">Title</);
  await app.close();
});

test('a change in a header alone is asked about, and found again after a crash', async () => {
  const app = await newPage();
  await app.open('a.docx', docx(lines(2), { parts: { 'header1.xml': p('Head') } }));
  await app.page.click('[aria-label="Header and footer"]');
  await app.page.waitForSelector('.side-edit');
  await type(app, 'ing for you');
  assert.equal(await app.page.evaluate(() => window.offsed.dirty()), true);
  await app.page.evaluate(() => window.offsed.copyNow());
  await app.page.close(); // as if the power went
  await app.reopen();
  await app.page.click('.home-copies .btn.primary');
  await app.page.waitForSelector('.leaf .header');
  assert.equal(await app.page.locator('.leaf .header').innerText(), 'Heading for you');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('on a narrow screen the text flows, and still prints in pages', async () => {
  const app = await newPage({ context: { viewport: { width: 420, height: 800 } } });
  await app.open('a.docx', docx(lines(150, 'Some words that make the line longer than the screen is wide.'), { parts: { 'header1.xml': p('Head') } }));
  await settled(app);
  assert.equal(await app.page.locator('.leaf').count(), 0);
  const box = await app.page.locator('#doc p').first().boundingBox();
  assert.ok(box.x >= 0 && box.x + box.width <= 420, JSON.stringify(box));
  const paper = await printed(app);
  assert.ok(paper.length >= 3);
  assert.equal(paper[1].header, 'Head');
  assert.equal(new Set(paper.flatMap((s) => s.text)).size, 150);
  // wide again: pages again
  await app.page.setViewportSize({ width: 1200, height: 800 });
  await settled(app);
  assert.equal(await app.page.locator('.leaf').count(), paper.length);
  assert.deepEqual(await outside(app), []);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a new document fills a phone, and can be tapped anywhere', async () => {
  const app = await newPage({ context: { viewport: { width: 390, height: 760 }, isMobile: true, hasTouch: true } });
  await app.page.tap('.home-actions button >> nth=0');
  await app.page.waitForSelector('.desk.fluid #doc');
  const box = (sel) => app.page.locator(sel).boundingBox();
  const [desk, doc, status] = [await box('.desk'), await box('#doc'), await box('.status')];
  assert.ok(Math.abs(status.y + status.height - 760) < 1 && Math.abs(desk.y + desk.height - status.y) < 1);
  assert.ok(Math.abs(doc.height - desk.height) < 1, `${doc.height} of ${desk.height}`);
  await app.page.touchscreen.tap(200, 600);
  await app.page.keyboard.type('hello');
  assert.equal(await app.page.locator('#doc').innerText(), 'hello');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a text box is read once', async () => {
  const app = await newPage();
  const text = (t) => `<w:p><w:r><w:t>${t}</w:t></w:r></w:p>`;
  const content = `<w:txbxContent>${text('in the')}${text('box')}</w:txbxContent>`;
  const both = `<w:p><w:r><w:t>before </w:t></w:r><w:r><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" Requires="wps"><w:drawing><wps:txbx>${content}</wps:txbx></w:drawing></mc:Choice><mc:Fallback><w:pict xmlns:v="urn:schemas-microsoft-com:vml"><v:textbox>${content}</v:textbox></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>`;
  await app.open('b.docx', docx(both));
  assert.equal((await app.page.locator('#doc p').first().innerText()).trim(), 'before in the box');
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('footnotes stand at the bottom of their page and endnotes after the text', async () => {
  const app = await newPage();
  const note = (k, id, text) => `<w:${k} w:id="${id}"><w:p><w:r><w:${k}Ref/></w:r><w:r><w:t xml:space="preserve"> ${text}</w:t></w:r></w:p></w:${k}>`;
  const ref = (k, id) => `<w:p><w:r><w:t>With a ${k}</w:t></w:r><w:r><w:${k}Reference w:id="${id}"/></w:r></w:p>`;
  const body = [lines(10), ref('footnote', 2), lines(20), ref('footnote', 3), lines(60), ref('footnote', 4), ref('endnote', 2), lines(3)].join('');
  const bytes = docx(body, { parts: { 'footnotes.xml': note('footnote', 2, 'The first') + note('footnote', 3, 'The second, which is longer. '.repeat(20)) + note('footnote', 4, 'The third'), 'endnotes.xml': note('endnote', 2, 'At the end') } });
  await app.open('a.docx', bytes);
  await settled(app);
  const numbers = () => app.page.$$eval('#doc .raw[data-kind="note"]', (r) => r.map((e) => e.textContent).join());
  assert.equal(await numbers(), '1,2,3,i');
  const notes = () => app.page.$$eval('.leaf', (l) => l.map((s) => [...s.querySelectorAll('.notes p')].map((q) => q.textContent.slice(0, 14)).join('|')));
  assert.deepEqual(await notes(), ['1 The first|2 The second, ', '3 The third|i At the end']);
  // no line of the text runs into them
  const gap = await app.page.evaluate(() => {
    const [leaf] = document.querySelectorAll('.leaf');
    const top = leaf.querySelector('.notes').getBoundingClientRect().top;
    const page = leaf.getBoundingClientRect();
    const last = [...document.querySelectorAll('#doc p')].map((e) => e.getBoundingClientRect()).filter((r) => r.top < page.bottom).at(-1);
    return top - last.bottom;
  });
  assert.ok(gap > -1 && gap < 30, `${gap}`);
  // one number less: the others follow, and the note goes from its page
  await app.page.locator('#doc p', { hasText: 'With a footnote' }).first().click();
  await app.page.keyboard.press('End');
  await app.page.keyboard.press('Backspace');
  await settled(app);
  assert.equal(await numbers(), '1,2,i');
  assert.match((await notes())[0], /^1 The second, $/);
  const paper = await printed(app);
  assert.equal(paper.length, 2);
  assert.deepEqual(paper.map((s) => s.notes.map((n) => n.slice(0, 11))), [['1 The secon'], ['2 The third', 'i At the en']]);
  const x = xml(await app.save('a.docx'));
  assert.equal(x.match(/<w:footnoteReference /g).length, 2);
  assert.deepEqual(app.errors, []);
  await app.close();
});

test('a file with a password, and one in the old format, are explained', async () => {
  const app = await newPage();
  // both begin like this; the first one has a stream with this name in it
  const ole = (name) => { const b = new Uint8Array(4096); b.set([0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]); [...name].forEach((c, i) => { b[1024 + i * 2] = c.charCodeAt(0); }); return b; };
  for (const [name, stream, says] of [['secret.docx', 'EncryptedPackage', /password/i], ['old.doc', 'WordDocument', /old format.*\.docx/i]]) {
    await app.put(name, ole(stream));
    await app.page.evaluate((n) => { window.__next.push(n); }, name);
    await app.page.keyboard.press('Control+o');
    await app.page.waitForFunction((r) => new RegExp(r, 'i').test(document.getElementById('toast')?.textContent), says.source);
  }
  await app.close();
});
