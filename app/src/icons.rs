//! The icons: lines on a field of 20 by 20.

use crate::host::Kind;
use egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use vello_cpu::kurbo::{Affine, BezPath, Stroke};
use vello_cpu::{Pixmap, RenderContext, Resources};

struct Icon {
    name: &'static str,
    line: &'static str,
    fill: &'static str,
    thin: &'static str,
    dashed: &'static str,
}

#[derive(Default)]
pub struct Icons {
    made: HashMap<(&'static str, u32), TextureHandle>,
}

impl Icons {
    /// The icon in white, to be tinted, for a size in pixels
    pub fn get(&mut self, ctx: &Context, name: &'static str, pixels: u32) -> &TextureHandle {
        self.made.entry((name, pixels)).or_insert_with(|| {
            ctx.load_texture(name, draw(name, pixels as u16), TextureOptions::LINEAR)
        })
    }
}

fn draw(name: &str, pixels: u16) -> ColorImage {
    let mut scene = RenderContext::new(pixels, pixels);
    scene.set_transform(Affine::scale(f64::from(pixels) / 20.0));
    scene.set_paint(vello_cpu::color::palette::css::WHITE);
    let path = |d: &str| BezPath::from_svg(d).unwrap_or_default();
    if let Some(icon) = ICONS.iter().find(|i| i.name == name) {
        scene.fill_path(&path(icon.fill));
        let round = |width| Stroke::new(width).with_caps(vello_cpu::kurbo::Cap::Round).with_join(vello_cpu::kurbo::Join::Round);
        scene.set_stroke(round(1.5));
        scene.stroke_path(&path(icon.line));
        scene.set_stroke(round(1.0));
        scene.stroke_path(&path(icon.thin));
        scene.set_stroke(Stroke::new(1.0).with_dashes(0.0, [2.0, 2.0]));
        scene.stroke_path(&path(icon.dashed));
    }
    picture(scene, pixels)
}

/// The large picture for a kind of document, on a field of 48 by 48
pub fn mark(kind: Kind, pixels: u32, ink: Color32, red: Color32) -> ColorImage {
    let mut scene = RenderContext::new(pixels as u16, pixels as u16);
    scene.set_transform(Affine::scale(f64::from(pixels) / 48.0));
    let caret = |x: i32, y: i32| format!("M{} {}l5-5 5 5", x - 5, y + 5);
    let lines: Vec<(f64, bool, String)> = match kind {
        Kind::Word => vec![(4.0, false, "M9 10h30M9 21h9M30 21h9M9 40h18".into()), (4.0, true, caret(24, 26))],
        Kind::Sheet => vec![
            (3.0, false, "M8 11a3 3 0 0 1 3-3h26a3 3 0 0 1 3 3v26a3 3 0 0 1-3 3H11a3 3 0 0 1-3-3zM8 19h32M19 8v32".into()),
            (4.0, true, "M19 19h13v11H19z".into()),
        ],
        Kind::Deck => vec![
            (3.0, false, "M7 11a3 3 0 0 1 3-3h28a3 3 0 0 1 3 3v16a3 3 0 0 1-3 3H10a3 3 0 0 1-3-3zM15 17h10M15 23h6".into()),
            (4.0, true, caret(24, 36)),
        ],
    };
    for (width, is_red, path) in lines {
        let [r, g, b, a] = if is_red { red } else { ink }.to_srgba_unmultiplied();
        scene.set_paint(vello_cpu::color::AlphaColor::from_rgba8(r, g, b, a));
        scene.set_stroke(Stroke::new(width).with_caps(vello_cpu::kurbo::Cap::Round).with_join(vello_cpu::kurbo::Join::Round));
        scene.stroke_path(&BezPath::from_svg(&path).unwrap_or_default());
    }
    picture(scene, pixels as u16)
}

fn picture(mut scene: RenderContext, pixels: u16) -> ColorImage {
    scene.flush();
    let mut image = Pixmap::new(pixels, pixels);
    scene.render(&mut image, &mut Resources::new());
    let data = image.data().iter().map(|p| Color32::from_rgba_premultiplied(p.r, p.g, p.b, p.a)).collect();
    ColorImage::new([pixels as usize; 2], data)
}

#[rustfmt::skip]
static ICONS: &[Icon] = &[
    Icon { name: "new", line: "M5 2.5h6.5L15 6v11.5H5zM11.5 2.5V6H15M10 9v6M7 12h6", fill: "", thin: "", dashed: "" },
    Icon { name: "open", line: "M2.5 5.5v10h13l2-7H6.5l-2 7M2.5 5.5v-2h5l1.5 2h6v3", fill: "", thin: "", dashed: "" },
    Icon { name: "save", line: "M4 3.5h9.5l2.5 2.5v10.5H4zM7 3.5v4h6v-4M7 16.5v-5h6v5", fill: "", thin: "", dashed: "" },
    Icon { name: "saveAs", line: "M3.5 3.5h8l2.5 2.5v3M3.5 3.5v13h5M6.5 3.5v3.5h5M11 17.5l1-3 5-5 2 2-5 5z", fill: "", thin: "", dashed: "" },
    Icon { name: "print", line: "M6 8V3.5h8V8M6 14H3.5V8h13v6H14M6 11.5h8v5H6z", fill: "", thin: "", dashed: "" },
    Icon { name: "undo", line: "M7.5 5L4 8.5 7.5 12M4 8.5h7.5a4 4 0 0 1 0 8H9", fill: "", thin: "", dashed: "" },
    Icon { name: "redo", line: "M12.5 5L16 8.5 12.5 12M16 8.5H8.5a4 4 0 0 0 0 8H11", fill: "", thin: "", dashed: "" },
    Icon { name: "grow", line: "M3 16l4-11h1l4 11M4.5 12h6M14 8l2.5-3L19 8", fill: "", thin: "", dashed: "" },
    Icon { name: "shrink", line: "M3 16l4-11h1l4 11M4.5 12h6M14 5l2.5 3L19 5", fill: "", thin: "", dashed: "" },
    Icon { name: "clear", line: "M4 16l4-11h1l2 5.5M5.5 12H9M12.5 12.5l5 5M17.5 12.5l-5 5", fill: "", thin: "", dashed: "" },
    Icon { name: "color", line: "M6 13L9.5 3.5h1L14 13M7.2 10h5.6", fill: "", thin: "", dashed: "" },
    Icon { name: "highlight", line: "M6 12.5l7.5-7.5 2.5 2.5-7.5 7.5H6zM11.5 7l2.5 2.5", fill: "", thin: "", dashed: "" },
    Icon { name: "alignLeft", line: "M3 4.5h14M3 8.5h9M3 12.5h14M3 16.5h9", fill: "", thin: "", dashed: "" },
    Icon { name: "alignCenter", line: "M3 4.5h14M5.5 8.5h9M3 12.5h14M5.5 16.5h9", fill: "", thin: "", dashed: "" },
    Icon { name: "alignRight", line: "M3 4.5h14M8 8.5h9M3 12.5h14M8 16.5h9", fill: "", thin: "", dashed: "" },
    Icon { name: "justify", line: "M3 4.5h14M3 8.5h14M3 12.5h14M3 16.5h14", fill: "", thin: "", dashed: "" },
    Icon { name: "bullets", line: "M8 5.5h9M8 10h9M8 14.5h9", fill: "M3.4 5.5a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0 -2.2 0ZM3.4 10a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0 -2.2 0ZM3.4 14.5a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0 -2.2 0Z", thin: "", dashed: "" },
    Icon { name: "numbering", line: "M3.5 4l1.2-.8V8M3.3 12.3c.2-.7 2.4-.9 2.2.5-.1.8-2.2 1.9-2.2 3.2h2.4M8.5 5.5h8.5M8.5 10h8.5M8.5 14.5h8.5", fill: "", thin: "", dashed: "" },
    Icon { name: "outdent", line: "M3 4.5h14M9 8.5h8M9 12.5h8M3 16.5h14M6.5 8L4 10.5 6.5 13", fill: "", thin: "", dashed: "" },
    Icon { name: "indent", line: "M3 4.5h14M9 8.5h8M9 12.5h8M3 16.5h14M3.5 8L6 10.5 3.5 13", fill: "", thin: "", dashed: "" },
    Icon { name: "firstLine", line: "M8 4.5h9M3 8.5h14M3 12.5h14M3 16.5h10M3 2.5v4", fill: "", thin: "", dashed: "" },
    Icon { name: "lineSpacing", line: "M9 4.5h8M9 8.5h8M9 12.5h8M9 16.5h8M5 3v14M3 5l2-2 2 2M3 15l2 2 2-2", fill: "", thin: "", dashed: "" },
    Icon { name: "image", line: "M3.5 4H16.5A1 1 0 0 1 17.5 5V15A1 1 0 0 1 16.5 16H3.5A1 1 0 0 1 2.5 15V5A1 1 0 0 1 3.5 4ZM5.6 8a1.4 1.4 0 1 0 2.8 0a1.4 1.4 0 1 0 -2.8 0ZM3 15l4.5-4.5 3 3 2-2 5 5", fill: "", thin: "", dashed: "" },
    Icon { name: "table", line: "M3.5 3.5H16.5A1 1 0 0 1 17.5 4.5V15.5A1 1 0 0 1 16.5 16.5H3.5A1 1 0 0 1 2.5 15.5V4.5A1 1 0 0 1 3.5 3.5ZM2.5 8h15M2.5 12.3h15M7.5 3.5v13M12.5 3.5v13", fill: "", thin: "", dashed: "" },
    Icon { name: "pageBreak", line: "M5 2.5v5h10v-5M5 17.5v-5h10v5M2.5 10h2M7 10h2M11 10h2M15.5 10h2", fill: "", thin: "", dashed: "" },
    Icon { name: "pageSetup", line: "M4.5 2.5h11v15h-11z", fill: "", thin: "M7.5 2.5v15M12.5 2.5v15M4.5 5.5h11M4.5 14.5h11", dashed: "" },
    Icon { name: "headFoot", line: "M4.5 2.5h11v15h-11zM7 5h6M7 15h6", fill: "", thin: "", dashed: "M4.5 7.5h11M4.5 12.5h11" },
    Icon { name: "link", line: "M8.5 11.5a3 3 0 0 0 4.2 0l3-3a3 3 0 0 0-4.2-4.2l-1 1M11.5 8.5a3 3 0 0 0-4.2 0l-3 3a3 3 0 0 0 4.2 4.2l1-1", fill: "", thin: "", dashed: "" },
    Icon { name: "find", line: "M3.5 8.5a5 5 0 1 0 10 0a5 5 0 1 0 -10 0ZM12.2 12.2l5 5", fill: "", thin: "", dashed: "" },
    Icon { name: "chevron", line: "M5.5 8l4.5 4.5L14.5 8", fill: "", thin: "", dashed: "" },
    Icon { name: "close", line: "M5 5l10 10M15 5L5 15", fill: "", thin: "", dashed: "" },
    Icon { name: "up", line: "M5.5 12.5L10 8l4.5 4.5", fill: "", thin: "", dashed: "" },
    Icon { name: "down", line: "M5.5 8l4.5 4.5L14.5 8", fill: "", thin: "", dashed: "" },
    Icon { name: "left", line: "M12.5 4.5L7 10l5.5 5.5", fill: "", thin: "", dashed: "" },
    Icon { name: "right", line: "M7.5 4.5L13 10l-5.5 5.5", fill: "", thin: "", dashed: "" },
    Icon { name: "rowAbove", line: "M3.5 9.5H16.5A1 1 0 0 1 17.5 10.5V16.5A1 1 0 0 1 16.5 17.5H3.5A1 1 0 0 1 2.5 16.5V10.5A1 1 0 0 1 3.5 9.5ZM2.5 13.5h15M10 2v6M7 5h6", fill: "", thin: "", dashed: "" },
    Icon { name: "rowBelow", line: "M3.5 2.5H16.5A1 1 0 0 1 17.5 3.5V9.5A1 1 0 0 1 16.5 10.5H3.5A1 1 0 0 1 2.5 9.5V3.5A1 1 0 0 1 3.5 2.5ZM2.5 6.5h15M10 12v6M7 15h6", fill: "", thin: "", dashed: "" },
    Icon { name: "colLeft", line: "M10.5 2.5H16.5A1 1 0 0 1 17.5 3.5V16.5A1 1 0 0 1 16.5 17.5H10.5A1 1 0 0 1 9.5 16.5V3.5A1 1 0 0 1 10.5 2.5ZM13.5 2.5v15M2 10h6M5 7v6", fill: "", thin: "", dashed: "" },
    Icon { name: "colRight", line: "M3.5 2.5H9.5A1 1 0 0 1 10.5 3.5V16.5A1 1 0 0 1 9.5 17.5H3.5A1 1 0 0 1 2.5 16.5V3.5A1 1 0 0 1 3.5 2.5ZM6.5 2.5v15M12 10h6M15 7v6", fill: "", thin: "", dashed: "" },
    Icon { name: "delRow", line: "M3.5 6H16.5A1 1 0 0 1 17.5 7V13A1 1 0 0 1 16.5 14H3.5A1 1 0 0 1 2.5 13V7A1 1 0 0 1 3.5 6ZM7.5 8l5 4M12.5 8l-5 4", fill: "", thin: "", dashed: "" },
    Icon { name: "delCol", line: "M7 2.5H13A1 1 0 0 1 14 3.5V16.5A1 1 0 0 1 13 17.5H7A1 1 0 0 1 6 16.5V3.5A1 1 0 0 1 7 2.5ZM8 7.5l4 5M12 7.5l-4 5", fill: "", thin: "", dashed: "" },
    Icon { name: "delTable", line: "M3.5 3.5H16.5A1 1 0 0 1 17.5 4.5V15.5A1 1 0 0 1 16.5 16.5H3.5A1 1 0 0 1 2.5 15.5V4.5A1 1 0 0 1 3.5 3.5ZM6.5 7.5l7 5M13.5 7.5l-7 5", fill: "", thin: "", dashed: "" },
    Icon { name: "zoomIn", line: "M5 10h10M10 5v10", fill: "", thin: "", dashed: "" },
    Icon { name: "zoomOut", line: "M5 10h10", fill: "", thin: "", dashed: "" },
    Icon { name: "more", line: "", fill: "M3.3 10a1.2 1.2 0 1 0 2.4 0a1.2 1.2 0 1 0 -2.4 0ZM8.8 10a1.2 1.2 0 1 0 2.4 0a1.2 1.2 0 1 0 -2.4 0ZM14.3 10a1.2 1.2 0 1 0 2.4 0a1.2 1.2 0 1 0 -2.4 0Z", thin: "", dashed: "" },
    Icon { name: "home", line: "M3 9.5L10 3.5l7 6M5 8v8.5h10V8", fill: "", thin: "", dashed: "" },
    Icon { name: "copy", line: "M8 6.5H15A1.5 1.5 0 0 1 16.5 8V15A1.5 1.5 0 0 1 15 16.5H8A1.5 1.5 0 0 1 6.5 15V8A1.5 1.5 0 0 1 8 6.5ZM13.5 6.5V4.5a1 1 0 0 0-1-1h-8a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h2", fill: "", thin: "", dashed: "" },
    Icon { name: "textbox", line: "M7 8h6M10 8v5", fill: "", thin: "", dashed: "M3.5 4H16.5A1 1 0 0 1 17.5 5V15A1 1 0 0 1 16.5 16H3.5A1 1 0 0 1 2.5 15V5A1 1 0 0 1 3.5 4Z" },
    Icon { name: "play", line: "M6.5 4.5v11l9-5.5z", fill: "", thin: "", dashed: "" },
    Icon { name: "borders", line: "", fill: "", thin: "M3 3h14v14H3zM3 10h14M10 3v14", dashed: "" },
    Icon { name: "borderAll", line: "M3 3h14v14H3zM3 10h14M10 3v14", fill: "", thin: "", dashed: "" },
    Icon { name: "borderOuter", line: "M3 3h14v14H3z", fill: "", thin: "", dashed: "M3 10h14M10 3v14" },
    Icon { name: "borderInner", line: "M3 10h14M10 3v14", fill: "", thin: "", dashed: "M3 3h14v14H3z" },
    Icon { name: "borderTop", line: "M3 3h14", fill: "", thin: "", dashed: "M3 3v14h14V3M3 10h14M10 3v14" },
    Icon { name: "borderBottom", line: "M3 17h14", fill: "", thin: "", dashed: "M3 17V3h14v14M3 10h14M10 3v14" },
    Icon { name: "borderLeft", line: "M3 3v14", fill: "", thin: "", dashed: "M3 3h14v14H3M3 10h14M10 3v14" },
    Icon { name: "borderRight", line: "M17 3v14", fill: "", thin: "", dashed: "M17 3H3v14h14M3 10h14M10 3v14" },
    Icon { name: "borderNone", line: "", fill: "", thin: "", dashed: "M3 3h14v14H3zM3 10h14M10 3v14" },
    Icon { name: "merge", line: "M2.5 4.5h15v11h-15zM6 10h3M14 10h-3M7.5 8L9.5 10l-2 2M12.5 8l-2 2 2 2", fill: "", thin: "", dashed: "" },
    Icon { name: "wrap", line: "M3 4.5h14M3 10h11.5a2.75 2.75 0 0 1 0 5.5H10M12 13.5l-2 2 2 2M3 15.5h4", fill: "", thin: "", dashed: "" },
    Icon { name: "top", line: "M3 3.5h14M10 17V7M6.5 10.5L10 7l3.5 3.5", fill: "", thin: "", dashed: "" },
    Icon { name: "middle", line: "M3 10h14M10 2v5M8 5l2 2 2-2M10 18v-5M8 15l2-2 2 2", fill: "", thin: "", dashed: "" },
    Icon { name: "bottom", line: "M3 16.5h14M10 3v10M6.5 9.5L10 13l3.5-3.5", fill: "", thin: "", dashed: "" },
    Icon { name: "fill", line: "M4 10.5l6-6 6 6-5.5 5.5a1 1 0 0 1-1.4 0zM10 4.5L8 2.5M4 10.5h12", fill: "", thin: "", dashed: "" },
    Icon { name: "percent", line: "M5 15.5l10-11M4 6.5a2 2 0 1 0 4 0a2 2 0 1 0 -4 0ZM12 13.5a2 2 0 1 0 4 0a2 2 0 1 0 -4 0Z", fill: "", thin: "", dashed: "" },
    Icon { name: "money", line: "M13.5 6.5C13 5 11.7 4.4 10 4.4c-2 0-3.5 1-3.5 2.7 0 3.8 7.2 1.8 7.2 5.8 0 1.8-1.6 2.8-3.7 2.8-2 0-3.5-.8-3.9-2.5M10 2.5v15", fill: "", thin: "", dashed: "" },
    Icon { name: "moreDecimals", line: "M3 16v0M6.5 9.5a2 2 0 0 1 4 0v4.5a2 2 0 0 1-4 0zM12.5 6h5M15 3.5l2.5 2.5-2.5 2.5", fill: "", thin: "", dashed: "" },
    Icon { name: "fewerDecimals", line: "M3 16v0M6.5 9.5a2 2 0 0 1 4 0v4.5a2 2 0 0 1-4 0zM12.5 6h5M15 3.5L12.5 6 15 8.5", fill: "", thin: "", dashed: "" },
    Icon { name: "sort", line: "M6 3.5v13M3 13.5l3 3 3-3M11 5h6M11 9.5h4.5M11 14h3", fill: "", thin: "", dashed: "" },
    Icon { name: "sortUp", line: "M5.5 16.5V4M2.5 7l3-3 3 3M11 15h6M11 10.5h4.5M11 6h3", fill: "", thin: "", dashed: "" },
    Icon { name: "sortDown", line: "M5.5 3.5V16M2.5 13l3 3 3-3M11 5h6M11 9.5h4.5M11 14h3", fill: "", thin: "", dashed: "" },
    Icon { name: "filter", line: "M3 4h14l-5.5 6.5V16l-3-1.5v-4z", fill: "", thin: "", dashed: "" },
    Icon { name: "freeze", line: "M3 3h14v14H3z", fill: "", thin: "M10 8v9M8 10h9", dashed: "" },
    Icon { name: "plus", line: "M10 4v12M4 10h12", fill: "", thin: "", dashed: "" },
    Icon { name: "check", line: "M4 10.5l4 4 8-9", fill: "", thin: "", dashed: "" },
    Icon { name: "sum", line: "M14.5 5.5V3.5H5l5.5 6.5L5 16.5h9.5v-2", fill: "", thin: "", dashed: "" },
    Icon { name: "eye", line: "M2 10s3-5.5 8-5.5 8 5.5 8 5.5-3 5.5-8 5.5S2 10 2 10zM7.8 10a2.2 2.2 0 1 0 4.4 0a2.2 2.2 0 1 0 -4.4 0Z", fill: "", thin: "", dashed: "" },
    Icon { name: "bold", line: "M6 3.75h4.6a3.05 3.05 0 0 1 0 6.1H6zM6 9.85h5.1a3.2 3.2 0 0 1 0 6.4H6zM6.9 3.75h4.6a3.05 3.05 0 0 1 0 6.1H6.9zM6.9 9.85h5.1a3.2 3.2 0 0 1 0 6.4H6.9z", fill: "", thin: "", dashed: "" },
    Icon { name: "italic", line: "M8.5 3.75h5M6.5 16.25h5M11.6 3.75l-3.2 12.5", fill: "", thin: "", dashed: "" },
    Icon { name: "underline", line: "M5.75 3.25v6a4.25 4.25 0 0 0 8.5 0v-6M4.75 17h10.5", fill: "", thin: "", dashed: "" },
    Icon { name: "strike", line: "M13.9 6.2c-.4-1.6-1.8-2.45-3.8-2.45-2.2 0-3.8 1.1-3.8 2.9 0 1 .5 1.7 1.3 2.2M6 13.6c.4 1.700 1.900 2.650 4.100 2.650 2.300 0 3.900-1.100 3.900-3 0-.7-.2-1.200-.6-1.650M3.500 10h13", fill: "", thin: "", dashed: "" },
    Icon { name: "sup", line: "M3.500 7.500l6.500 8.500M10 7.500L3.500 16", fill: "", thin: "M12.600 5c.1-1.200.9-1.900 2.100-1.900 1.100 0 1.900.6 1.900 1.600 0 1.500-3.700 2.300-4 4.100h4.200", dashed: "" },
    Icon { name: "sub", line: "M3.500 3.500L10 12M10 3.500L3.500 12", fill: "", thin: "M12.600 12.800c.1-1.200.9-1.900 2.100-1.900 1.100 0 1.900.6 1.900 1.600 0 1.500-3.700 2.300-4 4.100h4.200", dashed: "" },
    Icon { name: "painter", line: "M4 3.500h10.500v4H4zM14.500 5.500H17v5h-6.500v2.500M9 13h3v4.500H9z", fill: "", thin: "", dashed: "" },
    Icon { name: "cut", line: "M5.500 3.500l8 9.500M14.500 3.500l-8 9.500M5.500 13a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM14.500 13a2 2 0 1 0 0 4 2 2 0 0 0 0-4z", fill: "", thin: "", dashed: "" },
    Icon { name: "paste", line: "M7 4H4.500v13h11V4H13M7 2.750h6v3H7z", fill: "", thin: "M7.500 9.500h5M7.500 12.500h5", dashed: "" },
    Icon { name: "duplicate", line: "M7 7h10v10H7zM4.500 13H3V3h10v1.500", fill: "", thin: "", dashed: "" },
    Icon { name: "trash", line: "M3.500 5.500h13M8 5.500V3.500h4v2M5.500 5.500l.7 11h7.600l.7-11M8.500 8.500v5M11.500 8.500v5", fill: "", thin: "", dashed: "" },
];
