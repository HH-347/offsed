import { test } from 'node:test';
import assert from 'node:assert/strict';
import { decode, encode, parse, separator, typed, write } from '../src/csv.js';

const bytes = (s) => new TextEncoder().encode(s);

test('values between commas, in quotes, over several lines', () => {
  assert.deepEqual(parse('a,b\r\n"x, y","say ""hi""",\n"two\nlines",3', ','), [['a', 'b'], ['x, y', 'say "hi"', ''], ['two\nlines', '3']]);
  assert.deepEqual(parse('a;b\n\nc;d\n', ';'), [['a', 'b'], [''], ['c', 'd']]);
  assert.deepEqual(parse('', ','), [['']]);
  assert.deepEqual(parse('"open', ','), [['open']]);
});

test('what is written reads the same', () => {
  const rows = [['a,b', '"q"', ' x '], ['1\n2', '', 'z'], ['李明', '0012', '-5']];
  for (const sep of [',', ';', '\t']) assert.deepEqual(parse(write(rows, sep, '\r\n'), sep), rows);
});

test('the separator is found', () => {
  assert.equal(separator('a;b;c\n1,5;2;3\n2,5;2;3'), ';');
  assert.equal(separator('a\tb\n1\t2'), '\t');
  assert.equal(separator('"a;b;c;d",x\n"1;2;3",y'), ',');
  assert.equal(separator('one\ntwo'), ',');
});

test('encodings are recognised and kept', () => {
  const gbk = encode('姓名,金额\r\n李明,30\r\n', { encoding: 'gb18030' });
  assert.deepEqual([...gbk.slice(0, 4)], [0xd0, 0xd5, 0xc3, 0xfb]); // 姓名 as Excel in China writes it
  assert.equal(decode(gbk).encoding, 'gb18030');
  assert.equal(decode(gbk).text, '姓名,金额\r\n李明,30\r\n');
  const latin = new Uint8Array([...bytes('caf'), 0xe9, ...bytes(',M'), 0xfc, ...bytes('nchen')]);
  assert.equal(decode(latin).text, 'café,München');
  assert.deepEqual(encode('café,München', decode(latin)), latin);
  for (const encoding of ['utf-16le', 'utf-16be']) assert.equal(decode(encode('é李', { encoding })).text, 'é李');
  assert.equal(decode(bytes('é李')).encoding, 'utf-8');
  assert.deepEqual(encode('é', { encoding: 'utf-8', bom: true }), new Uint8Array([0xef, 0xbb, 0xbf, 0xc3, 0xa9]));
  // what the old encoding does not have
  assert.equal(decode(encode('李 🙂', { encoding: 'gb18030' })).text, '李 🙂');
});

test('values keep their digits and never become formulas', () => {
  assert.equal(typed('0012'), "'0012");
  assert.equal(typed('0.5'), '0.5');
  assert.equal(typed('0'), '0');
  assert.equal(typed('-0'), '-0');
  assert.equal(typed('=1+1'), "'=1+1");
  assert.equal(typed('-5'), '-5');
  assert.equal(typed('-abc'), "'-abc");
  assert.equal(typed("'quoted"), "''quoted");
});
