//! offsed: a small editor for Word, Excel and PowerPoint files, in one window.
//!
//! Nothing here needs a browser or a graphics card: egui works out the bars and
//! dialogs, parley the lines of text, vello_cpu paints the documents, and `raster`
//! paints egui's part over them.

pub mod app;
pub mod canvas;
pub mod deck;
pub mod driver;
pub mod host;
pub mod i18n;
pub mod icons;
pub mod paper;
pub mod raster;
pub mod recovery;
pub mod rich;
pub mod sheet;
pub mod text;
pub mod theme;
pub mod tools;
pub mod word;

use canvas::{Canvas, Ink};
use egui::epaint::textures::TexturesDelta;
use std::time::Duration;
use vello_cpu::{PixmapMut, RasterizerSettings, RenderContext, Resources};

/// A finished version is called what its tag on GitHub is called (.github/workflows/app.yml).
pub const VERSION: &str = match option_env!("OFFSED_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// The program without its window: it takes what was pressed and typed, and paints a picture.
pub struct Shell {
    pub ctx: egui::Context,
    pub app: app::App,
    textures: raster::Textures,
    scene: RenderContext,
    resources: Resources,
}

pub struct Frame {
    pub output: egui::PlatformOutput,
    /// When it wants to be painted again, if nothing happens
    pub again: Duration,
}

impl Shell {
    pub fn new(host: Box<dyn host::Host>) -> Shell {
        let ctx = egui::Context::default();
        let app = app::App::new(host);
        theme::set_up(&ctx, &app.text.fonts.collection);
        Shell { ctx, app, textures: Default::default(), scene: RenderContext::new(1, 1), resources: Resources::new() }
    }

    pub fn frame(&mut self, input: egui::RawInput, pixels: &mut [u32], width: usize, height: usize) -> Frame {
        let (w, h) = (width as u16, height as u16);
        if (self.scene.width(), self.scene.height()) != (w, h) {
            self.scene.reset_and_resize(w, h);
        }
        let Shell { ctx, app, scene, resources, textures } = self;
        let mut out = ctx.run_ui(input, |ui| {
            // (egui can ask for the same frame twice)
            scene.reset();
            let mut canvas = Canvas::new(scene, resources, f64::from(ui.ctx().pixels_per_point()));
            let theme = theme::Theme::of(ui.ctx());
            let all = canvas.visible();
            canvas.fill(all, Ink::from(theme.desk));
            app.show(ui, &mut canvas);
        });
        scene.flush();
        let bytes = unsafe { std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), pixels.len() * 4) };
        if let Some(target) = PixmapMut::new(w, h, bytes) {
            scene.render_with(target, resources, RasterizerSettings::default());
        }
        // from red, green, blue, alpha to what a window takes
        for p in pixels.iter_mut() {
            let v = u32::from_le(*p);
            *p = (v & 0xff) << 16 | v & 0xff00 | v >> 16 & 0xff;
        }
        let mut change: TexturesDelta = std::mem::take(&mut out.textures_delta);
        textures.set(&change);
        let triangles = ctx.tessellate(out.shapes, out.pixels_per_point);
        raster::paint(&mut raster::Frame { pixels, width, height }, textures, &triangles, out.pixels_per_point);
        textures.free(&change);
        change.clear();
        // egui breaks a word off when the keyboard goes to another field, and with Chinese typed
        // into a cell the first letter would be lost
        if let (true, Some(ime)) = (app.doc.as_mut().is_some_and(|d| d.goes_on_composing()), &mut out.platform_output.ime) {
            ime.should_interrupt_composition = false;
        }
        let again = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        Frame { output: out.platform_output, again }
    }
}
