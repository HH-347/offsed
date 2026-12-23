// A document must not be able to make offsed contact the internet or run a script.
import { test, after, before } from 'node:test';
import assert from 'node:assert/strict';
import { newPage, shutdown, patch } from './helpers.mjs';

let app;
before(async () => { app = await newPage(); });
after(shutdown);

const blank = async (make) => {
  await app.page.evaluate((m) => window.offsed[m](), make);
  await app.page.waitForSelector('.shell');
  const b64 = await app.page.evaluate(() => { let s = ''; for (const c of window.offsed.save()) s += String.fromCharCode(c); return btoa(s); });
  return new Uint8Array(Buffer.from(b64, 'base64'));
};

// pictures that CSS from the file managed to set
const backgrounds = (sel) => app.page.evaluate((q) => [...document.querySelectorAll(q)].map((e) => getComputedStyle(e).backgroundImage).filter((b) => b.includes('tracker')), sel);

test('fonts and colours in a Word file cannot load anything', async () => {
  const evil = patch(await blank('newDocument'), 'word/document.xml', (x) => x.replace(/<w:body>/, `<w:body>
    <w:p><w:pPr><w:jc w:val="left;background:url(http://tracker.example/a.png)"/></w:pPr>
    <w:r><w:rPr><w:rFonts w:ascii="x\\" w:hAnsi="x\\" w:eastAsia="; background:url(http://tracker.example/b.png); x:"/><w:color w:val="red;background:url(http://tracker.example/c.png)"/></w:rPr><w:t>evil font</w:t></w:r></w:p>`));
  const evil2 = patch(evil, 'word/styles.xml', (x) => x.replace(/<w:rPrDefault>[\s\S]*?<\/w:rPrDefault>/, `<w:rPrDefault><w:rPr><w:rFonts w:ascii="a\\" w:eastAsia=";} body{background:url(http://tracker.example/d.png)} .x{y:"/><w:color w:val="0;background:url(http://tracker.example/e.png)"/></w:rPr></w:rPrDefault>`));
  await app.open('evil.docx', evil2);
  await app.page.getByText('evil font').waitFor();
  await app.page.waitForTimeout(300);
  assert.deepEqual(app.requests, []);
  assert.deepEqual(await backgrounds('body, .doc *'), []);
});

test('fonts and colours in a slide cannot load anything or add markup', async () => {
  const evil = patch(await blank('newDeck'), 'ppt/slides/slide1.xml', (x) => x.replace(/<\/p:spTree>/, `
    <p:sp><p:nvSpPr><p:cNvPr id="90" name="t"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="900000" y="900000"/><a:ext cx="3000000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr>
    <p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"><a:solidFill><a:srgbClr val="0;background:url(http://tracker.example/f.png)"/></a:solidFill><a:latin typeface="x\\"/><a:ea typeface="; background:url(http://tracker.example/g.png); x:"/></a:rPr><a:t>evil slide</a:t></a:r></a:p></p:txBody></p:sp>
    <p:cxnSp><p:nvCxnSpPr><p:cNvPr id="91" name="l"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm><a:off x="1" y="1"/><a:ext cx="900000" cy="900000"/></a:xfrm><a:prstGeom prst="line"><a:avLst/></a:prstGeom><a:ln w="12700"><a:solidFill><a:srgbClr val="&quot;/&gt;&lt;image href=&quot;http://tracker.example/h.png&quot;/&gt;"/></a:solidFill></a:ln></p:spPr></p:cxnSp></p:spTree>`));
  await app.open('evil.pptx', evil);
  await app.page.getByText('evil slide').first().waitFor();
  await app.page.waitForTimeout(300);
  assert.deepEqual(app.requests, []);
  assert.equal(await app.page.locator('.slide image').count(), 0);
  assert.deepEqual(await backgrounds('.deck *'), []);
});

test('the page itself refuses scripts and anything from the network', async () => {
  const ran = await app.page.evaluate(async () => {
    const d = document.createElement('div');
    d.innerHTML = '<img src="http://tracker.example/x.png" onerror="window.__ran = 1">';
    document.body.append(d);
    const s = document.createElement('script');
    s.textContent = 'window.__ran = 2';
    document.body.append(s);
    let fetched = 'no';
    try { await fetch('http://tracker.example/y'); fetched = 'yes'; } catch { /* refused */ }
    await new Promise((r) => { setTimeout(r, 200); });
    d.remove(); s.remove();
    return [window.__ran, fetched];
  });
  assert.deepEqual(ran, [undefined, 'no']);
  assert.deepEqual(app.requests, []);
});
