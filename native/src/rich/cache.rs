//! Paragraphs that are laid out already: only what changes has to be done again.

use super::doc::{Block, Para};
use super::lines::{Dress, Lines, Setting};
use crate::text::TextEngine;
use std::collections::HashMap;
use std::rc::Rc;

struct Kept {
    /// (keeps the paragraph, so that no other one gets its address)
    block: Rc<Block>,
    set: Setting,
    column: f32,
    extra: u64,
    lines: Rc<Lines>,
    turn: u64,
}

#[derive(Default)]
pub struct LineCache {
    kept: HashMap<*const Block, Vec<Kept>>,
    turn: u64,
}

impl LineCache {
    /// The lines of a paragraph. `extra` stands for everything else they depend on.
    pub fn lay(&mut self, engine: &mut TextEngine, block: &Rc<Block>, set: &Setting, column: f32, extra: u64, dress: &dyn Dress) -> Rc<Lines> {
        let turn = self.turn;
        let list = self.kept.entry(Rc::as_ptr(block)).or_default();
        if let Some(k) = list.iter_mut().find(|k| k.column == column && k.extra == extra && k.set == *set) {
            k.turn = turn;
            return k.lines.clone();
        }
        let nothing = Para::default();
        let lines = Rc::new(Lines::new(engine, block.para().unwrap_or(&nothing), set, column, dress));
        list.push(Kept { block: block.clone(), set: set.clone(), column, extra, lines: lines.clone(), turn });
        lines
    }
    /// Once for every picture: forgets what was not needed for a while.
    pub fn next_turn(&mut self) {
        self.turn += 1;
        if self.turn % 64 == 0 {
            let old = self.turn - 64;
            self.kept.retain(|_, list| {
                list.retain(|k| k.turn >= old && Rc::strong_count(&k.block) > 1);
                !list.is_empty()
            });
        }
    }
    pub fn clear(&mut self) {
        self.kept.clear();
    }
}
