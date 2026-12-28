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
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;
use vello_cpu::{PixmapMut, RasterizerSettings, RenderContext, Resources};

/// The program without its window: it takes what was pressed and typed, and paints a picture.
pub struct Shell {
    pub ctx: egui::Context,
    pub app: app::App,
    textures: raster::Textures,
    scene: RenderContext,
    resources: Resources,
    /// How often in a row something has gone wrong
    failed: usize,
}

pub struct Frame {
    pub output: egui::PlatformOutput,
    /// When it wants to be painted again, if nothing happens
    pub again: Duration,
    /// Something went wrong: there is no picture, and `ctx` is a new one
    pub broken: bool,
}

impl Shell {
    pub fn new(host: Box<dyn host::Host>) -> Shell {
        let ctx = egui::Context::default();
        let app = app::App::new(host);
        theme::set_up(&ctx, &app.text.fonts.collection);
        Shell { ctx, app, textures: Default::default(), scene: RenderContext::new(1, 1), resources: Resources::new(), failed: 0 }
    }

    /// Paints once. A mistake in the program does not end it: the work of the person would
    /// be gone.
    pub fn frame(&mut self, input: egui::RawInput, pixels: &mut [u32], width: usize, height: usize) -> Frame {
        match catch_unwind(AssertUnwindSafe(|| self.paint(input, pixels, width, height))) {
            Ok(frame) => {
                self.failed = 0;
                frame
            }
            Err(_) => {
                self.start_over();
                Frame { output: Default::default(), again: Duration::ZERO, broken: true }
            }
        }
    }
    /// Does what stops the window for a while. Tells whether to paint again, and whether
    /// something went wrong.
    pub fn work(&mut self) -> (bool, bool) {
        match catch_unwind(AssertUnwindSafe(|| self.app.work())) {
            Ok(again) => (again, false),
            Err(_) => {
                self.start_over();
                (true, true)
            }
        }
    }
    fn start_over(&mut self) {
        self.failed += 1;
        let zoom = self.ctx.zoom_factor();
        self.ctx = egui::Context::default();
        self.ctx.set_zoom_factor(zoom);
        theme::set_up(&self.ctx, &self.app.text.fonts.collection);
        self.textures = Default::default();
        self.scene = RenderContext::new(1, 1);
        self.resources = Resources::new();
        if catch_unwind(AssertUnwindSafe(|| self.app.start_over(self.failed))).is_err() {
            self.app.doc = None;
        }
    }

    fn paint(&mut self, input: egui::RawInput, pixels: &mut [u32], width: usize, height: usize) -> Frame {
        let (w, h) = (width as u16, height as u16);
        if (self.scene.width(), self.scene.height()) != (w, h) {
            self.scene.reset_and_resize(w, h);
        }
        let Shell { ctx, app, scene, resources, textures, .. } = self;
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
        let again = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        Frame { output: out.platform_output, again, broken: false }
    }
}
