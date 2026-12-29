//! Shapes that are copied: taken out of a slide with everything they need, and put on
//! another one, also of another file. And what else has to be looked after when slides
//! are copied or deleted.

use super::*;
use std::sync::Arc;

/// A shape taken out of a file
#[derive(Clone)]
pub struct Piece {
    /// The file it is from
    file: u64,
    el: El,
    /// What it refers to; parts by their whole names (`/ppt/media/image1.png`)
    rels: Rels,
    parts: Vec<Part>,
}

/// A picture, or a chart, its workbook, ...
#[derive(Clone)]
struct Part {
    name: String,
    typ: String,
    data: Arc<Vec<u8>>,
    rels: Rels,
    /// Every copy needs one of its own
    own: bool,
}

#[derive(PartialEq, Clone, Copy)]
enum Use {
    /// Pictures and the like: any number of shapes show the same one
    Shared,
    /// Charts, diagrams, ...: there is one for each shape
    Own,
    /// Slides, layouts, ...: they belong to the file, not to a shape
    File,
}

fn use_of(typ: &str) -> Use {
    match typ.rsplit('/').next().unwrap_or("") {
        "image" | "audio" | "video" | "media" => Use::Shared,
        "slide" | "slideLayout" | "slideMaster" | "notesSlide" | "notesMaster"
        | "handoutMaster" | "theme" | "officeDocument" => Use::File,
        _ => Use::Own,
    }
}

/// Parts that a file gets while it is saved
#[derive(Default)]
pub(super) struct Adding {
    /// The new pictures that are on a slide
    pub(super) media: BTreeSet<String>,
    pub(super) parts: Vec<(String, Vec<u8>)>,
    /// What kinds of parts these are
    pub(super) types: Vec<(String, String)>,
}

/// Names of parts are written from the folder of the part that refers to them.
fn retarget(rels: &mut Rels, dir: &str, names: &HashMap<String, String>, adding: &mut Adding) {
    for r in rels.list.iter_mut().filter(|r| !r.external) {
        let name = r.target.trim_start_matches('/');
        let name = names.get(name).map_or(name, String::as_str).to_string();
        r.target = relative(dir, &name);
        if use_of(&r.typ) == Use::Shared {
            adding.media.insert(name);
        }
    }
}

impl Piece {
    pub(super) fn shape(&self) -> &El {
        &self.el
    }
}

impl PptDoc {
    /// A shape of a slide as it is in the file. A placeholder becomes a box that looks the
    /// same by itself: the slide it is put on may have no place for it.
    pub fn copy_shape(&self, slide: &str, n: usize) -> Option<Piece> {
        let s = self.slides.iter().find(|s| s.key == slide)?;
        let tree = s.doc.root.child("p:cSld")?.child("p:spTree")?;
        let mut el = tree
            .elements()
            .filter(|e| is_shape(&e.name))
            .nth(n)?
            .clone();
        self.stand_alone(&mut el, s);
        // the names its XML uses may be explained further up
        for holder in [&s.doc.root, s.doc.root.child("p:cSld")?, tree] {
            for (k, v) in &holder.attrs {
                let prefix = k.strip_prefix("xmlns:").unwrap_or("");
                if !matches!(prefix, "" | "a" | "r" | "p") && uses(&el, prefix) {
                    el.set_attr(k, v);
                }
            }
        }
        let mut ids = BTreeSet::new();
        links(&mut el, &mut |_, id| {
            ids.insert(id.clone());
        });
        let dir = s.part.as_deref().map_or("ppt/slides".into(), dir_of);
        let mut rels = s.rels.clone();
        rels.list.retain(|r| ids.contains(&r.id));
        let mut parts = Vec::new();
        self.gather(&mut rels, &dir, &mut parts);
        Some(Piece {
            file: self.number,
            el,
            rels,
            parts,
        })
    }

    /// Reads what these refer to, and what that refers to; from then on they name the parts
    /// by their whole names.
    fn gather(&self, rels: &mut Rels, dir: &str, parts: &mut Vec<Part>) {
        for r in rels.list.iter_mut().filter(|r| !r.external) {
            let name = resolve(dir, &r.target);
            r.target = format!("/{name}");
            let usage = use_of(&r.typ);
            if usage == Use::File || parts.len() > 999 || parts.iter().any(|p| p.name == name) {
                continue;
            }
            let new = self.media.iter().find(|m| m.part == name);
            let data = match new {
                Some(m) => m.data.clone(),
                None => match self.pkg.read(&name) {
                    Ok(data) => data,
                    Err(_) => continue,
                },
            };
            let at = parts.len();
            parts.push(Part {
                typ: new.map_or_else(|| self.type_of(&name), |m| m.typ.clone()),
                data: Arc::new(data),
                rels: Rels::parse(None).expect("no relationships"),
                own: usage == Use::Own,
                name: name.clone(),
            });
            if let Ok(mut inner) = Rels::parse(self.pkg.read(&rels_path(&name)).ok()) {
                self.gather(&mut inner, &dir_of(&name), parts);
                parts[at].rels = inner;
            }
        }
    }

    /// What kind of part it is, as the file says
    fn type_of(&self, name: &str) -> String {
        let types = self.pkg.read("[Content_Types].xml").ok();
        let types = types.and_then(|t| xml::parse(&t).ok());
        let ext = name.rsplit('.').next().unwrap_or("");
        let find = |key: &str, value: &str| {
            let list = types.as_ref()?.root.elements();
            let mut same = list.filter(|e| {
                e.attr(key)
                    .is_some_and(|v| v.trim_start_matches('/').eq_ignore_ascii_case(value))
            });
            same.find_map(|e| e.attr("ContentType")).map(str::to_string)
        };
        find("PartName", name)
            .or_else(|| find("Extension", ext))
            .unwrap_or_else(|| mime_of(&ext.to_ascii_lowercase()).into())
    }

    /// Makes a piece known to this file. Returns the name to show and save it by, and which
    /// pictures are called differently here.
    pub fn add_piece(&mut self, piece: &Piece) -> (String, Vec<(String, String)>) {
        let mut piece = piece.clone();
        let mut renamed = Vec::new();
        if piece.file != self.number {
            // its pictures come along; the slides it has links to do not
            for p in piece.parts.iter_mut().filter(|p| !p.own) {
                let ext = p.name.rsplit('.').next().unwrap_or("bin").to_string();
                let name = self.add_image(p.data.to_vec(), &ext);
                if let Some(m) = self.media.last_mut() {
                    m.typ = p.typ.clone();
                }
                renamed.push((std::mem::replace(&mut p.name, name.clone()), name));
            }
            let rename = |rels: &mut Rels| {
                rels.list
                    .retain(|r| r.external || use_of(&r.typ) != Use::File);
                for r in rels.list.iter_mut().filter(|r| !r.external) {
                    if let Some((_, new)) = renamed.iter().find(|(old, _)| r.target[1..] == **old) {
                        r.target = format!("/{new}");
                    }
                }
            };
            rename(&mut piece.rels);
            piece.parts.iter_mut().for_each(|p| rename(&mut p.rels));
            piece.file = self.number;
        }
        self.pieces.push(piece);
        (format!("piece:{}", self.pieces.len()), renamed)
    }

    /// Copies a copy, by the name it has here.
    pub fn copy_piece(&self, key: &str) -> Option<Piece> {
        self.piece(key).cloned()
    }

    pub(super) fn piece(&self, key: &str) -> Option<&Piece> {
        let n: usize = key.strip_prefix("piece:")?.parse().ok()?;
        self.pieces.get(n.checked_sub(1)?)
    }

    /// A piece as it is on a slide with this layout, like the shapes in [`PptDoc::model`]
    pub fn piece_model(&self, key: &str, layout: &str) -> Option<Value> {
        let piece = self.piece(key)?;
        let src = Src {
            dir: "",
            rels: &piece.rels,
            layout: None,
            master: None,
        };
        let mut v = self.shape(&piece.el, &self.ctx_for(layout), &src, true, (1.0, 1.0))?;
        v["piece"] = json!(key);
        Some(v)
    }

    /// The same as XML, for a slide in the folder `dir` with these relationships
    pub(super) fn place(
        &self,
        piece: &Piece,
        dir: &str,
        max_id: &mut i64,
        rels: &mut Rels,
        adding: &mut Adding,
    ) -> El {
        let names = self.copy_parts(&piece.parts, adding);
        let mut own = piece.rels.clone();
        retarget(&mut own, dir, &names, adding);
        let ids: HashMap<&str, String> = own
            .list
            .iter()
            .map(|r| (r.id.as_str(), rels.add_full(&r.typ, &r.target, r.external)))
            .collect();
        let mut el = piece.el.clone();
        links(&mut el, &mut |kind, id| match ids.get(id.as_str()) {
            Some(new) => id.clone_from(new),
            None => {
                id.clear();
                *kind = Linked::Nowhere;
            }
        });
        renumber(&mut el, max_id, &mut HashMap::new());
        el
    }

    /// Adds copies of the parts that each shape has for itself; returns their new names.
    fn copy_parts(&self, parts: &[Part], adding: &mut Adding) -> HashMap<String, String> {
        let mut names = HashMap::new();
        for p in parts.iter().filter(|p| p.own) {
            let (stem, ext) = p.name.rsplit_once('.').unwrap_or((&p.name, "bin"));
            let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
            let taken = |name: &String| {
                self.pkg.names.contains(name) || adding.types.iter().any(|(n, _)| n == name)
            };
            let mut n = 1;
            let name = loop {
                let name = format!("{stem}{n}.{ext}");
                if !taken(&name) {
                    break name;
                }
                n += 1;
            };
            adding.types.push((name.clone(), p.typ.clone()));
            names.insert(p.name.clone(), name);
        }
        for p in parts.iter().filter(|p| p.own) {
            let name = &names[&p.name];
            if !p.rels.list.is_empty() {
                let mut rels = p.rels.clone();
                retarget(&mut rels, &dir_of(name), &names, adding);
                let bytes = rels.to_bytes_without(&BTreeSet::new());
                adding.parts.push((rels_path(name), bytes));
            }
            adding.parts.push((name.clone(), p.data.to_vec()));
        }
        names
    }

    /// The copy of a slide gets charts, diagrams and the like of its own.
    pub(super) fn own_parts(&self, rels: &mut Rels, dir: &str, adding: &mut Adding) {
        let mut own = rels.clone();
        own.list
            .retain(|r| !r.external && use_of(&r.typ) == Use::Own);
        let mut parts = Vec::new();
        self.gather(&mut own, dir, &mut parts);
        let names = self.copy_parts(&parts, adding);
        retarget(&mut own, dir, &names, adding);
        for new in own.list {
            if let Some(r) = rels.list.iter_mut().find(|r| r.id == new.id) {
                r.target = new.target;
            }
        }
    }

    /// Writes what a placeholder takes from its layout and master into the shape itself.
    fn stand_alone(&self, el: &mut El, slide: &Slide) {
        let Some(ph) = ph_of(el) else { return };
        let layout = self.parts.get(&slide.layout).and_then(|l| l.sp_tree());
        let master = self.master_of(&slide.layout);
        // the nearest one first
        let above: Vec<&El> = [
            layout.and_then(|t| find_ph(t, &ph, false)),
            master
                .and_then(|m| m.sp_tree())
                .and_then(|t| find_ph(t, &ph, true)),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(Node::El(nv)) = el
            .children
            .iter_mut()
            .find(|n| matches!(n, Node::El(e) if e.name.starts_with("p:nv")))
        {
            if let Some(pr) = nv.child_mut("p:nvPr") {
                pr.remove_children("p:ph");
            }
            if let Some(c) = nv.child_mut("p:cNvSpPr") {
                c.remove_children("a:spLocks");
                c.set_attr("txBox", "1");
            }
        }
        if el.name == "p:graphicFrame" {
            if el.child("p:xfrm").and_then(geom_of).is_none()
                && let Some(x) = above.iter().find_map(|a| xfrm_of(a))
            {
                let mut x = x.clone();
                x.name = "p:xfrm".into();
                el.remove_children("p:xfrm");
                let at = el.elements().count().min(1);
                el.children.insert(at, Node::El(x));
            }
            return;
        }
        const LOOK: [&[&str]; 5] = [
            &["a:xfrm"],
            &["a:custGeom", "a:prstGeom"],
            FILLS,
            &["a:ln"],
            &["a:effectLst", "a:effectDag"],
        ];
        let place = |e: &El| LOOK.iter().position(|g| g.contains(&e.name.as_str()));
        // (a style of its own comes before what the layout says)
        let styled = el.child("p:style").is_some();
        if el.child("p:spPr").is_none() {
            el.children.insert(1, Node::El(El::new("p:spPr")));
        }
        if let Some(pr) = el.child_mut("p:spPr") {
            for (i, _) in LOOK.iter().enumerate() {
                if styled && i > 1 || pr.elements().any(|e| place(e) == Some(i)) {
                    continue;
                }
                let mut inherited = above.iter().filter_map(|a| a.child("p:spPr"));
                if let Some(e) = inherited.find_map(|p| p.elements().find(|e| place(e) == Some(i)))
                {
                    pr.children.push(Node::El(e.clone()));
                } else if i == 1 {
                    let rect = El::new("a:prstGeom").with_attr("prst", "rect");
                    pr.children
                        .push(Node::El(rect.with_child(El::new("a:avLst"))));
                }
            }
            sort(pr, |e| place(e).unwrap_or(LOOK.len()));
        }
        if el.name != "p:sp" {
            return;
        }
        // the text: its frame, and how each level of the outline looks
        let own = el.child("p:txBody").cloned();
        let font = el.child("p:style").and_then(|s| s.child("a:fontRef"));
        let colored = font.is_some_and(|f| f.elements().next().is_some());
        let bodies: Vec<&El> = above
            .iter()
            .filter_map(|a| a.child("p:txBody"))
            .rev()
            .chain(&own)
            .collect();
        let mut frame = El::new("a:bodyPr");
        for b in bodies.iter().filter_map(|b| b.child("a:bodyPr")) {
            overlay(&mut frame, b);
        }
        let styles = master.and_then(|m| m.doc.root.child("p:txStyles"));
        let style = styles.and_then(|s| {
            s.child(match master_kind(&ph.typ) {
                "title" => "p:titleStyle",
                "body" => "p:bodyStyle",
                _ => "p:otherStyle",
            })
        });
        let list_of = |b: &&El| b.child("a:lstStyle").cloned();
        let own_list = own.as_ref().and_then(|b| list_of(&b));
        let inherited = bodies
            .iter()
            .take(bodies.len() - usize::from(own.is_some()));
        let inherited: Vec<El> = style
            .cloned()
            .into_iter()
            .chain(inherited.filter_map(list_of))
            .collect();
        let mut list = El::new("a:lstStyle");
        for n in 1..=9 {
            let mut level = El::new(&format!("a:lvl{n}pPr"));
            let add = |level: &mut El, l: &El| {
                let own = l.child(&level.name);
                for p in l.child("a:defPPr").into_iter().chain(own) {
                    overlay(level, p);
                }
            };
            inherited.iter().for_each(|l| add(&mut level, l));
            if colored && let Some(look) = level.child_mut("a:defRPr") {
                FILLS.iter().for_each(|f| look.remove_children(f));
            }
            own_list.iter().for_each(|l| add(&mut level, l));
            if !level.attrs.is_empty() || !level.children.is_empty() {
                list.children.push(Node::El(level));
            }
        }
        let mut body = own.unwrap_or_else(|| {
            let empty = El::new("a:p").with_child(El::new("a:endParaRPr"));
            El::new("p:txBody").with_child(empty)
        });
        body.remove_children("a:bodyPr");
        body.remove_children("a:lstStyle");
        body.children.insert(0, Node::El(list));
        body.children.insert(0, Node::El(frame));
        el.remove_children("p:txBody");
        let end = |n: &Node| matches!(n, Node::El(e) if e.name == "p:extLst");
        let at = el.children.iter().position(end);
        el.children
            .insert(at.unwrap_or(el.children.len()), Node::El(body));
    }

    // -------------------------------------------------------- slides that are gone

    /// Links to slides that are no longer there lead nowhere, like in PowerPoint.
    pub(super) fn cut_links(root: &mut El, rels: &mut Rels, dir: &str, gone: &HashSet<String>) {
        let lost = |r: &crate::docx::Rel| {
            !r.external && r.typ.ends_with("/slide") && gone.contains(&resolve(dir, &r.target))
        };
        let ids: Vec<String> = rels
            .list
            .iter()
            .filter(|r| lost(r))
            .map(|r| r.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        rels.list.retain(|r| !ids.contains(&r.id));
        rels.changed = true;
        links(root, &mut |kind, id| {
            if ids.contains(id) {
                id.clear();
                *kind = Linked::Nowhere;
            }
        });
    }

    /// The outline remembers which slides were folded.
    pub(super) fn forget_in_view(
        &self,
        gone: &HashSet<String>,
        changed: &mut HashMap<String, Vec<u8>>,
    ) -> Result<()> {
        let view = "ppt/viewProps.xml";
        let Ok(bytes) = self.pkg.read(&rels_path(view)) else {
            return Ok(());
        };
        let mut rels = Rels::parse(Some(bytes))?;
        let lost = |r: &crate::docx::Rel| !r.external && gone.contains(&resolve("ppt", &r.target));
        let ids: Vec<String> = rels
            .list
            .iter()
            .filter(|r| lost(r))
            .map(|r| r.id.clone())
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        fn forget(e: &mut El, ids: &[String]) {
            let lost = |id: &str| ids.iter().any(|i| i == id);
            e.children
                .retain(|n| !matches!(n, Node::El(e) if e.attr("r:id").is_some_and(lost)));
            elements_mut(e).for_each(|c| forget(c, ids));
        }
        let mut doc = xml::parse(&self.pkg.read(view)?)?;
        forget(&mut doc.root, &ids);
        rels.list.retain(|r| !ids.contains(&r.id));
        changed.insert(view.into(), doc.to_bytes());
        changed.insert(rels_path(view), rels.to_bytes_without(&BTreeSet::new()));
        Ok(())
    }

    /// Custom shows and sections list the slides too. `slides` are those there are now, in
    /// their order, by their numbers and relationships.
    pub(super) fn update_lists(pres: &mut El, slides: &[(String, String)]) {
        if let Some(shows) = pres.child_mut("p:custShowLst") {
            let there = |n: &Node| !matches!(n, Node::El(e) if e.name == "p:sld" && e.attr("r:id").is_some_and(|id| !slides.iter().any(|s| s.1 == id)));
            for show in elements_mut(shows) {
                if let Some(list) = show.child_mut("p:sldLst") {
                    list.children.retain(there);
                }
            }
            let empty = |e: &El| {
                e.child("p:sldLst")
                    .is_none_or(|l| l.elements().next().is_none())
            };
            shows
                .children
                .retain(|n| !matches!(n, Node::El(e) if e.name == "p:custShow" && empty(e)));
            if shows.elements().next().is_none() {
                pres.remove_children("p:custShowLst");
            }
        }
        let Some(ext) = pres.child_mut("p:extLst") else {
            return;
        };
        let list = elements_mut(ext)
            .find_map(|e| elements_mut(e).find(|e| e.name.ends_with(":sectionLst")));
        let Some(list) = list else { return };
        let sections = || list.elements().filter(|e| e.name.ends_with(":section"));
        let ids_of = |s: &El| -> Vec<String> {
            let list = s.elements().find(|e| e.name.ends_with(":sldIdLst"));
            let ids = list.into_iter().flat_map(|l| l.elements());
            ids.filter_map(|e| e.attr("id").map(str::to_string))
                .collect()
        };
        let old: Vec<Vec<String>> = sections().map(ids_of).collect();
        if old.is_empty() || old.concat().iter().eq(slides.iter().map(|s| &s.0)) {
            return;
        }
        // slides that were moved or added are in the section of the one before them
        let homes: Vec<Option<usize>> = slides
            .iter()
            .map(|(id, _)| old.iter().position(|s| s.contains(id)))
            .collect();
        let stay = longest_rising(&homes);
        let mut new: Vec<Vec<&str>> = vec![Vec::new(); old.len()];
        let mut at = homes
            .iter()
            .zip(&stay)
            .find_map(|(h, stay)| h.filter(|_| *stay))
            .unwrap_or(0);
        for ((id, _), (home, stays)) in slides.iter().zip(homes.iter().zip(&stay)) {
            if let (Some(home), true) = (home, stays) {
                at = *home;
            }
            new[at].push(id);
        }
        let named = |list: &El, end: &str| {
            let prefix = list.name.split(':').next().unwrap_or("p14").to_string();
            format!("{prefix}:{end}")
        };
        let (holder, one) = (named(list, "sldIdLst"), named(list, "sldId"));
        for (section, ids) in elements_mut(list)
            .filter(|e| e.name.ends_with(":section"))
            .zip(new)
        {
            if section.child(&holder).is_none() {
                section.children.insert(0, Node::El(El::new(&holder)));
            }
            let Some(list) = section.child_mut(&holder) else {
                continue;
            };
            list.children = ids
                .iter()
                .map(|id| Node::El(El::new(&one).with_attr("id", id)))
                .collect();
        }
    }
}

/// Which of these are on the longest way through them on which they never fall
fn longest_rising(list: &[Option<usize>]) -> Vec<bool> {
    // how long the way to each is, and which one comes before it
    let mut best: Vec<(usize, Option<usize>)> = Vec::with_capacity(list.len());
    for (i, v) in list.iter().enumerate() {
        let Some(v) = v else {
            best.push((0, None));
            continue;
        };
        let before = (0..i)
            .filter(|j| list[*j].is_some_and(|w| w <= *v))
            .max_by_key(|j| (best[*j].0, *j));
        best.push((before.map_or(1, |j| best[j].0 + 1), before));
    }
    let mut on = vec![false; list.len()];
    let mut at = (0..list.len())
        .filter(|i| best[*i].0 > 0)
        .max_by_key(|i| best[*i].0);
    while let Some(i) = at {
        on[i] = true;
        at = best[i].1;
    }
    on
}

fn elements_mut(e: &mut El) -> impl Iterator<Item = &mut El> {
    e.children.iter_mut().filter_map(|n| match n {
        Node::El(e) => Some(e),
        _ => None,
    })
}

fn sort(e: &mut El, place: impl Fn(&El) -> usize) {
    let mut kids: Vec<El> = e.elements().cloned().collect();
    kids.sort_by_key(|k| place(k));
    e.children = kids.into_iter().map(Node::El).collect();
}

/// Puts the settings of `over` on those of `under`: attributes and elements take the place of
/// those that say the same thing.
fn overlay(under: &mut El, over: &El) {
    for (k, v) in &over.attrs {
        under.set_attr(k, v);
    }
    // what there can be one of, in the order in which it is written
    const SAME: &[&[&str]] = &[
        &["a:prstTxWarp"],
        &["a:noAutofit", "a:normAutofit", "a:spAutoFit"],
        &["a:lnSpc"],
        &["a:spcBef"],
        &["a:spcAft"],
        &["a:buClrTx", "a:buClr"],
        &["a:buSzTx", "a:buSzPct", "a:buSzPts"],
        &["a:buFontTx", "a:buFont"],
        &["a:buNone", "a:buAutoNum", "a:buChar", "a:buBlip"],
        &["a:tabLst"],
        &["a:defRPr"],
        &["a:ln"],
        FILLS,
        &["a:effectLst", "a:effectDag"],
        &["a:highlight"],
        &["a:uLnTx", "a:uLn"],
        &["a:uFillTx", "a:uFill"],
        &["a:latin"],
        &["a:ea"],
        &["a:cs"],
        &["a:sym"],
        &["a:hlinkClick"],
        &["a:hlinkMouseOver"],
        &["a:rtl"],
        &["a:scene3d"],
        &["a:sp3d", "a:flatTx"],
        &["a:extLst"],
    ];
    let place = |e: &El| SAME.iter().position(|s| s.contains(&e.name.as_str()));
    for new in over.elements() {
        let at = place(new).unwrap_or(SAME.len());
        let same = |e: &El| place(e).unwrap_or(SAME.len()) == at && at < SAME.len();
        if new.name == "a:defRPr"
            && let Some(old) = under.child_mut("a:defRPr")
        {
            overlay(old, new);
            continue;
        }
        under
            .children
            .retain(|n| !matches!(n, Node::El(e) if same(e)));
        under.children.push(Node::El(new.clone()));
    }
    sort(under, |e| place(e).unwrap_or(SAME.len()));
}

/// Does the XML use names with this prefix?
fn uses(e: &El, prefix: &str) -> bool {
    let with = |name: &str| name.split_once(':').is_some_and(|(p, _)| p == prefix);
    let said = |v: &str| v.split_whitespace().any(|w| w == prefix);
    with(&e.name)
        || e.attrs
            .iter()
            .any(|(k, v)| with(k) || (k == "Requires" || k.ends_with(":Ignorable")) && said(v))
        || e.elements().any(|c| uses(c, prefix))
}

#[derive(PartialEq)]
enum Linked {
    Somewhere,
    Nowhere,
}

/// Visits everything that refers to a relationship. What it is a link to can be changed.
fn links(e: &mut El, visit: &mut dyn FnMut(&mut Linked, &mut String)) {
    let mut linked = Linked::Somewhere;
    for (k, v) in e.attrs.iter_mut() {
        if k.starts_with("r:") && !v.is_empty() {
            visit(&mut linked, v);
        }
    }
    if linked == Linked::Nowhere && e.name.starts_with("a:hlink") {
        e.set_attr("action", "ppaction://noaction");
    }
    elements_mut(e).for_each(|c| links(c, visit));
}

/// Shapes get numbers that are free. Lines stay tied to the shapes that came along.
fn renumber(e: &mut El, max: &mut i64, new: &mut HashMap<String, String>) {
    number_shapes(e, max, new);
    tie_lines(e, new);
}

fn number_shapes(e: &mut El, max: &mut i64, new: &mut HashMap<String, String>) {
    if e.name == "p:cNvPr" {
        let old = e.attr("id").unwrap_or("").to_string();
        let id = new.entry(old).or_insert_with(|| {
            *max += 1;
            max.to_string()
        });
        e.set_attr("id", id);
        // the mark by which PowerPoint tells shapes apart
        if let Some(list) = e.child_mut("a:extLst") {
            list.children.retain(|n| !matches!(n, Node::El(x) if x.elements().any(|c| c.name.ends_with(":creationId"))));
            if list.elements().next().is_none() {
                e.remove_children("a:extLst");
            }
        }
    }
    elements_mut(e).for_each(|c| number_shapes(c, max, new));
}

fn tie_lines(e: &mut El, new: &HashMap<String, String>) {
    let tie = |n: &Node| matches!(n, Node::El(e) if matches!(e.name.as_str(), "a:stCxn" | "a:endCxn") && !e.attr("id").is_some_and(|id| new.contains_key(id)));
    e.children.retain(|n| !tie(n));
    for c in elements_mut(e) {
        if matches!(c.name.as_str(), "a:stCxn" | "a:endCxn")
            && let Some(id) = c.attr("id").and_then(|id| new.get(id)).cloned()
        {
            c.set_attr("id", &id);
        }
        tie_lines(c, new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLIDE: &str = "ppt/slides/slide1.xml";

    /// A deck of so many slides, the first one with these shapes, and with more parts
    fn deck(shapes: &str, slides: usize, more: &[(&str, &str)]) -> PptDoc {
        let mut d = PptDoc::blank().unwrap();
        let layout = d.slides[0].layout.clone();
        let mut list =
            vec![json!({"key": SLIDE, "shapes": d.model().unwrap()["slides"][0]["shapes"]})];
        for _ in 1..slides {
            let new = d.new_slide(&layout).unwrap();
            list.push(json!({"key": new["key"], "shapes": new["shapes"]}));
        }
        let d = PptDoc::open(d.save(&json!({"slides": list})).unwrap()).unwrap();
        let mut changed = HashMap::new();
        let x = String::from_utf8(d.pkg.read(SLIDE).unwrap()).unwrap();
        let x = x.replace("</p:spTree>", &format!("{shapes}</p:spTree>"));
        changed.insert(SLIDE.to_string(), x.into_bytes());
        let mut added = Vec::new();
        for (name, data) in more {
            let data = data.as_bytes().to_vec();
            if d.pkg.names.iter().any(|n| n == name) {
                changed.insert(name.to_string(), data);
            } else {
                added.push((name.to_string(), data));
            }
        }
        PptDoc::open(d.pkg.rebuild(&changed, &added, &HashSet::new()).unwrap()).unwrap()
    }

    fn shapes_of(d: &PptDoc) -> Vec<Value> {
        let m = d.model().unwrap();
        let slides = m["slides"].as_array().unwrap();
        slides
            .iter()
            .map(|s| json!({"key": s["key"], "shapes": s["shapes"]}))
            .collect()
    }

    fn rels_with(more: &str) -> String {
        format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{R_NS}/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>{more}</Relationships>"
        )
    }

    /// Everything the slides refer to is there, and no number is used twice.
    pub(crate) fn check(d: &PptDoc) {
        for s in &d.slides {
            let mut root = s.doc.root.clone();
            let dir = dir_of(s.part.as_deref().unwrap());
            links(&mut root, &mut |_, id| {
                let r = s
                    .rels
                    .get(id)
                    .unwrap_or_else(|| panic!("{} has no {id}", s.key));
                assert!(
                    r.external || d.pkg.names.contains(&resolve(&dir, &r.target)),
                    "{} is not there",
                    r.target
                );
            });
            fn ids(e: &El, all: &mut Vec<String>) {
                if e.name == "p:cNvPr" {
                    all.push(e.attr("id").unwrap().into());
                }
                e.elements().for_each(|c| ids(c, all));
            }
            let mut all = Vec::new();
            ids(&root, &mut all);
            let one: HashSet<&String> = all.iter().collect();
            assert_eq!(one.len(), all.len(), "{all:?}");
        }
    }

    #[test]
    fn a_copy_has_everything_with_it() {
        let shapes = "<p:pic><p:nvPicPr><p:cNvPr id=\"7\" name=\"P\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rId7\"/><a:srcRect l=\"10000\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm rot=\"5400000\"><a:off x=\"1\" y=\"2\"/><a:ext cx=\"300\" cy=\"400\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>\
            <p:sp><p:nvSpPr><p:cNvPr id=\"8\" name=\"Box\"><a:hlinkClick r:id=\"rId8\"/></p:cNvPr><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"5\" y=\"6\"/><a:ext cx=\"700\" cy=\"800\"/></a:xfrm><a:prstGeom prst=\"roundRect\"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>text</a:t></a:r></a:p></p:txBody></p:sp>\
            <p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"9\" name=\"Chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"1\" y=\"1\"/><a:ext cx=\"9\" cy=\"9\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"rId9\"/></a:graphicData></a:graphic></p:graphicFrame>";
        let rels = rels_with(&format!(
            "<Relationship Id=\"rId7\" Type=\"{R_NS}/image\" Target=\"../media/image1.png\"/><Relationship Id=\"rId8\" Type=\"{R_NS}/hyperlink\" Target=\"https://example.com/\" TargetMode=\"External\"/><Relationship Id=\"rId9\" Type=\"{R_NS}/chart\" Target=\"../charts/chart1.xml\"/>"
        ));
        let chart_rels = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{R_NS}/package\" Target=\"../embeddings/Sheet1.xlsx\"/><Relationship Id=\"rId2\" Type=\"{R_NS}/image\" Target=\"../media/image1.png\"/></Relationships>"
        );
        let types = {
            let t = PptDoc::blank()
                .unwrap()
                .pkg
                .read("[Content_Types].xml")
                .unwrap();
            String::from_utf8(t).unwrap().replace("</Types>", "<Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"xlsx\" ContentType=\"application/x-book\"/><Override PartName=\"/ppt/charts/chart1.xml\" ContentType=\"application/x-chart\"/><Override PartName=\"/ppt/slides/slide2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/></Types>")
        };
        let mut d = deck(
            shapes,
            2,
            &[
                ("ppt/slides/_rels/slide1.xml.rels", &rels),
                ("ppt/media/image1.png", "a picture"),
                ("ppt/charts/chart1.xml", "<chart/>"),
                ("ppt/charts/_rels/chart1.xml.rels", &chart_rels),
                ("ppt/embeddings/Sheet1.xlsx", "a workbook"),
                ("[Content_Types].xml", &types),
            ],
        );
        let slides = shapes_of(&d);
        let first = slides[0]["shapes"].as_array().unwrap().clone();
        let at = first.len() - 3;
        // onto the second slide of the same file, and the chart twice
        let mut second = slides[1]["shapes"].as_array().unwrap().clone();
        let before = second.len();
        for n in [at, at + 1, at + 2, at + 2] {
            let piece = d.copy_shape(SLIDE, n).unwrap();
            let (key, renamed) = d.add_piece(&piece);
            assert!(renamed.is_empty());
            let shown = d.piece_model(&key, &d.slides[1].layout).unwrap();
            for k in ["kind", "img", "fill", "text", "rot", "crop", "w"] {
                assert_eq!(shown[k], first[n][k], "{k}");
            }
            second.push(
                json!({"piece": key, "moved": true, "x": 1000 + n, "y": 20, "w": 30, "h": 40}),
            );
        }
        // and the first slide once more
        let again = d.duplicate_slide(SLIDE).unwrap();
        let edit = json!({"slides": [slides[0], {"key": slides[1]["key"], "shapes": second}, {"key": again, "shapes": first}]});
        let new = PptDoc::open(d.save(&edit).unwrap()).unwrap();
        check(&new);
        let shapes = shapes_of(&new);
        let pasted = &shapes[1]["shapes"].as_array().unwrap()[before..];
        assert_eq!(pasted.len(), 4);
        assert_eq!(
            (&pasted[0]["img"], &pasted[0]["x"], &pasted[0]["rot"]),
            (
                &json!("ppt/media/image1.png"),
                &json!(1000 + at),
                &json!(90.0)
            )
        );
        assert_eq!(pasted[1]["text"], first[at + 1]["text"]);
        // there is one picture, but each chart is there for itself with its workbook
        let count = |start: &str| {
            new.pkg
                .names
                .iter()
                .filter(|n| n.starts_with(start))
                .count()
        };
        assert_eq!(
            (
                count("ppt/media/"),
                count("ppt/charts/chart"),
                count("ppt/embeddings/")
            ),
            (1, 4, 4)
        );
        let types = String::from_utf8(new.pkg.read("[Content_Types].xml").unwrap()).unwrap();
        assert_eq!(types.matches("application/x-chart").count(), 4);
        let rels =
            String::from_utf8(new.pkg.read("ppt/charts/_rels/chart4.xml.rels").unwrap()).unwrap();
        assert!(
            rels.contains("../embeddings/Sheet4.xlsx") && rels.contains("../media/image1.png"),
            "{rels}"
        );

        // into another file
        let mut other = PptDoc::blank().unwrap();
        let mut slides = shapes_of(&other);
        for n in [at, at + 2] {
            let (key, renamed) = other.add_piece(&d.copy_shape(SLIDE, n).unwrap());
            assert_eq!(renamed.len(), 1);
            let shown = other.piece_model(&key, &other.slides[0].layout).unwrap();
            assert!(
                n != at
                    || shown["img"] == renamed[0].1.as_str()
                        && other.media(&renamed[0].1).unwrap().0 == b"a picture"
            );
            slides[0]["shapes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"piece": key}));
        }
        let new = PptDoc::open(other.save(&json!({"slides": slides})).unwrap()).unwrap();
        check(&new);
        assert!(
            new.pkg.names.contains(&"ppt/charts/chart1.xml".into())
                && new.pkg.names.contains(&"ppt/embeddings/Sheet1.xlsx".into())
        );
    }

    #[test]
    fn a_placeholder_looks_the_same_by_itself() {
        let mut d = PptDoc::blank().unwrap();
        let layout = d.model().unwrap()["layouts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["name"] == "Title and Content")
            .unwrap()["key"]
            .as_str()
            .unwrap()
            .to_string();
        let new = d.new_slide(&layout).unwrap();
        let key = new["key"].as_str().unwrap();
        let shapes = new["shapes"].as_array().unwrap();
        for (n, s) in shapes.iter().enumerate() {
            let (piece, _) = d.add_piece(&d.copy_shape(key, n).unwrap());
            let copy = d.piece_model(&piece, &d.slides[0].layout).unwrap();
            assert!(copy["ph"].is_null());
            for k in ["x", "y", "w", "h", "text"] {
                assert_eq!(copy[k], s[k], "{k}");
            }
            // the levels below the first one too
            for level in 0..5 {
                let at = |place: Value| d.at_level(&place, &json!({}), level).unwrap();
                let own = at(json!({"slide": key, "n": n}));
                assert_eq!(own["lvl"], level);
                assert_eq!(
                    own,
                    at(json!({"slide": key, "piece": piece})),
                    "level {level}"
                );
            }
        }
    }

    #[test]
    fn paragraphs_change_their_level() {
        let mut d = PptDoc::blank().unwrap();
        let layout = d.model().unwrap()["layouts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["name"] == "Title and Content")
            .unwrap()["key"]
            .as_str()
            .unwrap()
            .to_string();
        let new = d.new_slide(&layout).unwrap();
        let body = &new["shapes"][1];
        let place = json!({"slide": new["key"], "n": 1});
        let first = body["text"]["doc"]["content"][0]["attrs"].clone();
        let mut own = first.clone();
        own["align"] = json!("center");
        let second = d.at_level(&place, &own, 1).unwrap();
        assert_eq!(
            (&second["lvl"], &second["align"]),
            (&json!(1), &json!("center"))
        );
        assert!(
            second["look"]["left"].as_f64() > first["look"]["left"].as_f64(),
            "{second}"
        );
        assert!(second["look"]["size"].as_f64() < first["look"]["size"].as_f64());
        assert!(second["ppr"].as_str().unwrap().contains("lvl=\"1\""));
        own["align"] = Value::Null;
        assert_eq!(d.at_level(&place, &own, 0).unwrap()["look"], first["look"]);
        // a new box has no bullets, but goes in
        let place = json!({"slide": new["key"], "empty": true});
        let left = |level| {
            d.at_level(&place, &json!({}), level).unwrap()["look"]["left"]
                .as_f64()
                .unwrap_or(0.0)
        };
        assert!(left(0) == 0.0 && left(2) > left(1) && left(1) > 0.0);
    }

    #[test]
    fn the_file_forgets_deleted_slides() {
        let link = "<p:sp><p:nvSpPr><p:cNvPr id=\"8\" name=\"Go\"><a:hlinkClick r:id=\"rId8\" action=\"ppaction://hlinksldjump\"/></p:cNvPr><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"5\" y=\"6\"/><a:ext cx=\"700\" cy=\"800\"/></a:xfrm></p:spPr></p:sp>";
        let rels = rels_with(&format!(
            "<Relationship Id=\"rId8\" Type=\"{R_NS}/slide\" Target=\"slide3.xml\"/>"
        ));
        let plain = deck("", 5, &[]);
        let pres = String::from_utf8(plain.pkg.read("ppt/presentation.xml").unwrap()).unwrap();
        let ids: Vec<(String, String)> = plain
            .pres
            .root
            .child("p:sldIdLst")
            .unwrap()
            .elements()
            .map(|e| (e.attr("id").unwrap().into(), e.attr("r:id").unwrap().into()))
            .collect();
        let section = |name: &str, of: &[usize]| {
            format!(
                "<p14:section name=\"{name}\" id=\"{{{name}}}\"><p14:sldIdLst>{}</p14:sldIdLst></p14:section>",
                of.iter()
                    .map(|i| format!("<p14:sldId id=\"{}\"/>", ids[*i].0))
                    .collect::<String>()
            )
        };
        let sections = format!(
            "<p:extLst><p:ext uri=\"{{521415D9-36F7-43E2-AB2F-B90AF26B5E84}}\"><p14:sectionLst xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\">{}{}</p14:sectionLst></p:ext></p:extLst>",
            section("A", &[0, 1, 2]),
            section("B", &[3, 4])
        );
        let shows = format!(
            "<p:custShowLst><p:custShow name=\"one\" id=\"0\"><p:sldLst><p:sld r:id=\"{}\"/></p:sldLst></p:custShow><p:custShow name=\"two\" id=\"1\"><p:sldLst><p:sld r:id=\"{}\"/><p:sld r:id=\"{}\"/></p:sldLst></p:custShow></p:custShowLst>",
            ids[2].1, ids[2].1, ids[0].1
        );
        let without = pres
            .split("<p:extLst>")
            .next()
            .unwrap()
            .replace("</p:presentation>", "");
        let pres = format!(
            "{}</p:presentation>",
            without.replace(
                "<p:defaultTextStyle>",
                &format!("{shows}<p:defaultTextStyle>")
            ) + &sections
        );
        let mut d = deck(
            link,
            5,
            &[
                ("ppt/slides/_rels/slide1.xml.rels", &rels),
                ("ppt/presentation.xml", &pres),
            ],
        );
        let slides = shapes_of(&d);
        // the third one is deleted, the second one goes to the end, and there is a new one
        let layout = d.slides[0].layout.clone();
        let new = d.new_slide(&layout).unwrap();
        let edit = json!({"slides": [slides[0], {"key": new["key"], "shapes": new["shapes"]}, slides[3], slides[4], slides[1]]});
        let d = PptDoc::open(d.save(&edit).unwrap()).unwrap();
        check(&d);
        let x = d.slides[0].doc.root.to_xml();
        assert!(
            x.contains("<a:hlinkClick r:id=\"\" action=\"ppaction://noaction\"/>"),
            "{x}"
        );
        assert!(d.slides[0].rels.of_type("/slide").is_none());
        let x = d.pres.root.to_xml();
        assert!(
            !x.contains("name=\"one\"")
                && x.contains(&format!(
                    "<p:sldLst><p:sld r:id=\"{}\"/></p:sldLst>",
                    ids[0].1
                )),
            "{x}"
        );
        let list: Vec<&str> = d
            .pres
            .root
            .child("p:sldIdLst")
            .unwrap()
            .elements()
            .filter_map(|e| e.attr("id"))
            .collect();
        let of = |name: &str| -> Vec<&str> {
            x.split(&format!("name=\"{name}\""))
                .nth(1)
                .unwrap()
                .split("</p14:section>")
                .next()
                .unwrap()
                .split("sldId id=\"")
                .skip(1)
                .map(|p| p.split('"').next().unwrap())
                .collect()
        };
        assert_eq!((of("A"), of("B")), (list[..2].to_vec(), list[2..].to_vec()));
    }

    #[test]
    fn finds_what_stayed_in_order() {
        let list = |v: &[usize]| longest_rising(&v.iter().map(|n| Some(*n)).collect::<Vec<_>>());
        assert_eq!(list(&[0, 0, 1, 1]), [true; 4]);
        assert_eq!(
            list(&[0, 0, 1, 1, 0, 1]),
            [true, true, true, true, false, true]
        );
        assert_eq!(list(&[0, 1, 0, 0, 1]), [true, false, true, true, true]);
        assert_eq!(longest_rising(&[None, Some(1), None]), [false, true, false]);
        assert!(longest_rising(&[]).is_empty());
    }

    #[test]
    fn every_part_has_a_type() {
        // LibreOffice used to name the type of each list of relationships by itself
        let blank = PptDoc::blank().unwrap();
        let types = String::from_utf8(blank.pkg.read("[Content_Types].xml").unwrap()).unwrap();
        let rels = "application/vnd.openxmlformats-package.relationships+xml";
        let one = format!("<Default Extension=\"rels\" ContentType=\"{rels}\"/>");
        assert!(types.contains(&one));
        let lists: String = blank
            .pkg
            .names
            .iter()
            .filter(|n| n.ends_with(".rels"))
            .map(|n| format!("<Override PartName=\"/{n}\" ContentType=\"{rels}\"/>"))
            .collect();
        let types = types
            .replace(&one, "")
            .replace("</Types>", &format!("{lists}</Types>"));
        let mut d = deck("", 1, &[("[Content_Types].xml", &types)]);
        assert!(
            !String::from_utf8(d.pkg.read("[Content_Types].xml").unwrap())
                .unwrap()
                .contains(&one)
        );
        let shapes = shapes_of(&d)[0]["shapes"].clone();
        let key = d.duplicate_slide(SLIDE).unwrap();
        let d = PptDoc::open(
            d.save(&json!({"slides": [{"key": key, "shapes": shapes}]}))
                .unwrap(),
        )
        .unwrap();
        let types = String::from_utf8(d.pkg.read("[Content_Types].xml").unwrap()).unwrap();
        assert!(
            types.contains(&one)
                && !types.contains("slide1.xml.rels")
                && types.contains("slideMaster1.xml.rels"),
            "{types}"
        );
    }
}
