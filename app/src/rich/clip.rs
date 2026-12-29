//! Copying and pasting text. What is copied here keeps everything when it is pasted
//! here; other programs get it as HTML and as plain text.

use super::doc::*;
use super::edit::Fragment;
use super::html;
use super::lines::Dress;
use crate::host::Clip;
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

/// Where something was copied from
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// From the document with this number; what refers to other parts of a file only
    /// makes sense in the same one
    Own(u64),
    /// From another document that is or was open here
    Other,
    Outside,
}

struct Copied {
    text: String,
    fragment: Fragment,
    document: u64,
    /// What another document needs to use it, such as its pictures
    with: Option<Rc<dyn Any>>,
}

thread_local! {
    static COPIED: RefCell<Option<Copied>> = const { RefCell::new(None) };
}

fn same(a: &str, b: &str) -> bool {
    let tidy = |s: &str| s.replace("\r\n", "\n").trim_end_matches('\n').to_string();
    tidy(a) == tidy(b)
}

/// `with` is for another document of the same kind: see [`with`].
pub fn copy(fragment: Fragment, document: u64, dress: &dyn Dress, media: html::Media, with: Option<Rc<dyn Any>>) -> Clip {
    let mut text = Doc { blocks: fragment.blocks.clone(), page: None }.plain();
    text.retain(|c| c != OBJECT);
    let html = html::write(&fragment.blocks, dress, media);
    COPIED.with(|c| *c.borrow_mut() = Some(Copied { text: text.clone(), fragment, document, with }));
    Clip { text: if cfg!(windows) { text.replace('\n', "\r\n") } else { text }, html, ..Clip::default() }
}

/// What came with the text that was copied last
pub fn with<T: 'static>() -> Option<Rc<T>> {
    COPIED.with(|c| c.borrow().as_ref()?.with.clone()?.downcast::<T>().ok())
}

/// What is on the clipboard as text with formats; `plain` leaves them out
pub fn paste(clip: &Clip, document: u64, plain: bool) -> (Fragment, From) {
    if !plain {
        let own = COPIED.with(|c| c.borrow().as_ref().filter(|c| same(&c.text, &clip.text)).map(|c| (c.fragment.clone(), if c.document == document { From::Own(document) } else { From::Other })));
        if let Some(own) = own {
            return own;
        }
        if !clip.html.trim().is_empty() {
            let blocks = html::read(&clip.html);
            let any = blocks.iter().any(|b| b.para().is_none_or(|p| !p.content.is_empty()));
            if any {
                // a single line goes into the one it is put in; of more, the first one keeps its look
                return (Fragment { open_start: blocks.len() == 1, open_end: blocks.last().is_some_and(|b| b.para().is_some()), blocks }, From::Outside);
            }
        }
    }
    let text = clip.text.replace("\r\n", "\n");
    let blocks: Blocks = text.split(['\n', '\r']).map(|l| para(Para { attrs: Attrs::new(), content: Content::plain(l, &no_marks()) })).collect();
    if text.is_empty() {
        return (Fragment::default(), From::Outside);
    }
    (Fragment { blocks, open_start: true, open_end: true }, From::Outside)
}
