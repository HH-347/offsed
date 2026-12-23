// Printing: what goes on paper is laid out in a box of its own, which is all that is
// seen there.
import { host } from './host.js';

// Sizes of paper in millimetres, by the number Windows and Excel give them.
export const PAPER = {
  9: ['A4', 210, 297], 8: ['A3', 297, 420], 11: ['A5', 148, 210], 1: ['Letter', 215.9, 279.4], 5: ['Legal', 215.9, 355.6],
};
export const MM = 96 / 25.4; // pixels in a millimetre

// Prints `nodes` with the style sheet `css`. `name` is offered for the PDF.
export async function printNodes(nodes, css, name) {
  const box = document.createElement('div');
  box.id = 'print';
  box.append(...nodes);
  const style = document.createElement('style');
  style.textContent = `@media print { #app, #toast { display: none !important; } } #print { display: none; } @media print { #print { display: block; } }\n${css}`;
  document.head.append(style);
  document.body.append(box);
  await Promise.all([...box.querySelectorAll('img')].map((i) => i.decode().catch(() => {})));
  const title = document.title;
  document.title = name.replace(/\.[^.]+$/, '');
  const done = new Promise((resolve) => {
    // the browser says when it is over; if not, going on working does (not the keys
    // that asked for printing, which are still on their way)
    window.addEventListener('afterprint', resolve, { once: true });
    setTimeout(() => { for (const e of ['pointerdown', 'keydown']) window.addEventListener(e, resolve, { once: true }); }, 400);
  });
  try {
    host.print();
    await done;
  } finally {
    box.remove();
    style.remove();
    document.title = title;
  }
}
