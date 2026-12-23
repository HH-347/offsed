// The dialog for paper, direction and margins.
import { t, lang } from './i18n.js';

// In twentieths of a point, as Word writes them.
const PAPERS = [
  ['A4', 11906, 16838], ['A3', 16838, 23811], ['A5', 8391, 11906], ['B5', 10318, 14570], ['16K', 10433, 14742],
  ['Letter', 12240, 15840], ['Legal', 12240, 20160],
];
const near = (a, b) => Math.abs(a - b) < 30;

// Asks for a page like `was`. Gives { w, h, top, bottom, left, right }, or null.
export async function pageSetup(was, { dialog, h }) {
  const inches = lang === 'en' && /-(US|CA|PH)$/.test(navigator.language);
  const unit = inches ? 1440 : 1440 / 2.54;
  const wide = was.w > was.h;
  const [short, long] = wide ? [was.h, was.w] : [was.w, was.h];
  const known = PAPERS.find(([, w, l]) => near(w, short) && near(l, long));
  const papers = known ? PAPERS : [[t('customPaper'), short, long], ...PAPERS];
  const paper = h('select', { class: 'field' }, papers.map(([name], i) => h('option', { value: i }, name)));
  paper.value = String(known ? PAPERS.indexOf(known) : 0);
  const way = h('select', { class: 'field' }, h('option', { value: '' }, t('portrait')), h('option', { value: '1' }, t('landscape')));
  way.value = wide ? '1' : '';
  const sides = ['top', 'bottom', 'left', 'right'].map((k) => {
    const f = h('input', { class: 'field', type: 'number', min: 0, step: inches ? 0.1 : 0.1, value: Math.round((was[k] / unit) * 100) / 100, 'aria-label': `${t('margins')}: ${t(`${k}M`)}` });
    return { k, f, was: f.value };
  });
  const ok = await dialog(t('pageSetup'), h('div', { class: 'form' },
    h('div', { class: 'two' },
      h('label', {}, h('span', {}, t('paper')), paper),
      h('label', {}, h('span', {}, t('orientation')), way)),
    h('div', { class: 'form-head' }, `${t('margins')} (${t(inches ? 'inch' : 'cm')})`),
    h('div', { class: 'two four' }, sides.map(({ k, f }) => h('label', {}, h('span', {}, t(`${k}M`)), f)))), [
    { label: t('ok'), value: true, primary: true },
    { label: t('cancel'), value: false },
  ]);
  if (!ok) return null;
  const [, a, b] = papers[Number(paper.value)];
  const now = way.value ? { w: b, h: a } : { w: a, h: b };
  if (near(now.w, was.w) && near(now.h, was.h)) Object.assign(now, { w: was.w, h: was.h });
  for (const { k, f, was: before } of sides) {
    const n = Number.parseFloat(f.value);
    now[k] = f.value === before || !(n >= 0) ? was[k] : Math.round(n * unit);
  }
  // something has to be left to write on
  if (now.w - now.left - now.right < 720) Object.assign(now, { left: was.left, right: was.right });
  if (now.h - now.top - now.bottom < 720) Object.assign(now, { top: was.top, bottom: was.bottom });
  return now;
}
