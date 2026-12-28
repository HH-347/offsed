//! Paints egui's triangles into a picture in memory, so that no graphics card is needed.

use egui::epaint::{ClippedPrimitive, Mesh, Primitive, Vertex, textures::TexturesDelta};
use egui::{Color32, TextureId};
use std::collections::HashMap;

#[derive(Default)]
pub struct Textures(HashMap<TextureId, egui::ColorImage>);

impl Textures {
    pub fn set(&mut self, delta: &TexturesDelta) {
        for (id, change) in delta.set.iter().flat_map(|(id, all)| all.iter().map(move |c| (id, c))) {
            let egui::ImageData::Color(image) = &change.image;
            match change.pos {
                None => {
                    self.0.insert(*id, image.as_ref().clone());
                }
                Some([x, y]) => {
                    let Some(whole) = self.0.get_mut(id) else { continue };
                    let width = whole.width();
                    let w = image.width();
                    for (row, line) in image.pixels().chunks_exact(w).enumerate() {
                        let start = (y + row) * width + x;
                        whole.pixels_mut()[start..start + w].copy_from_slice(line);
                    }
                }
            }
        }
    }
    pub fn free(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.0.remove(id);
        }
    }
}

/// The picture: one `0RGB` value for each pixel
pub struct Frame<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub height: usize,
}

/// `color` (with its alpha multiplied in) over a pixel
#[inline(always)]
fn over(below: u32, color: Color32) -> u32 {
    let [r, g, b, a] = color.to_array();
    let color = (r as u32) << 16 | (g as u32) << 8 | b as u32;
    if a == 255 {
        return color;
    }
    // two channels at a time, divided by 255
    let rest = 255 - a as u32;
    let rb = (below & 0x00ff_00ff) * rest + 0x0080_0080;
    let rb = ((rb + ((rb >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff;
    let g = (below & 0x0000_ff00) * rest + 0x0000_8000;
    let g = ((g + ((g >> 8) & 0x0000_ff00)) >> 8) & 0x0000_ff00;
    color.wrapping_add(rb | g)
}

fn tint(texel: Color32, color: Color32) -> Color32 {
    if color == Color32::WHITE {
        return texel;
    }
    let [r, g, b, a] = texel.to_array();
    let [cr, cg, cb, ca] = color.to_array();
    let mul = |x: u8, y: u8| ((x as u32 * y as u32 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(mul(r, cr), mul(g, cg), mul(b, cb), mul(a, ca))
}

struct Clip {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

pub fn paint(frame: &mut Frame, textures: &Textures, primitives: &[ClippedPrimitive], scale: f32) {
    for ClippedPrimitive { clip_rect, primitive } in primitives {
        let Primitive::Mesh(mesh) = primitive else { continue };
        let Some(texture) = textures.0.get(&mesh.texture_id) else { continue };
        let edge = |v: f32, max: usize| (v * scale).round().clamp(0.0, max as f32) as usize;
        let clip = Clip {
            x0: edge(clip_rect.min.x, frame.width),
            y0: edge(clip_rect.min.y, frame.height),
            x1: edge(clip_rect.max.x, frame.width),
            y1: edge(clip_rect.max.y, frame.height),
        };
        if clip.x0 < clip.x1 && clip.y0 < clip.y1 {
            paint_mesh(frame, texture, mesh, &clip, scale);
        }
    }
}

fn paint_mesh(frame: &mut Frame, texture: &egui::ColorImage, mesh: &Mesh, clip: &Clip, scale: f32) {
    let corner = |i: u32| {
        let mut v = mesh.vertices[i as usize];
        v.pos.x *= scale;
        v.pos.y *= scale;
        v
    };
    let mut indices = mesh.indices.as_slice();
    while let [a, b, c, rest @ ..] = indices {
        let (a, b, c) = (corner(*a), corner(*b), corner(*c));
        // letters and most rectangles are two triangles that make up a box
        if let [d, e, f, after @ ..] = rest
            && let Some((min, max)) = as_box(&[a, b, c, corner(*d), corner(*e), corner(*f)])
        {
            paint_box(frame, texture, clip, &min, &max);
            indices = after;
            continue;
        }
        paint_triangle(frame, texture, clip, &a, &b, &c);
        indices = rest;
    }
}

/// The upper left and lower right corner, if these triangles are an upright box
/// with a single colour
fn as_box(v: &[Vertex; 6]) -> Option<(Vertex, Vertex)> {
    let (mut min, mut max) = (v[0], v[0]);
    for p in v {
        if p.color != v[0].color {
            return None;
        }
        if p.pos.x <= min.pos.x && p.pos.y <= min.pos.y {
            min = *p;
        }
        if p.pos.x >= max.pos.x && p.pos.y >= max.pos.y {
            max = *p;
        }
    }
    if min.pos.x >= max.pos.x || min.pos.y >= max.pos.y {
        return None;
    }
    // every corner is one of the four, and each of the four is there
    let mut seen = 0u8;
    for p in v {
        let right = p.pos.x == max.pos.x;
        let below = p.pos.y == max.pos.y;
        if !(right || p.pos.x == min.pos.x) || !(below || p.pos.y == min.pos.y) {
            return None;
        }
        if p.uv.x != (if right { max.uv.x } else { min.uv.x }) || p.uv.y != (if below { max.uv.y } else { min.uv.y }) {
            return None;
        }
        seen |= 1 << (right as u8 + 2 * below as u8);
    }
    (seen == 15).then_some((min, max))
}

fn paint_box(frame: &mut Frame, texture: &egui::ColorImage, clip: &Clip, min: &Vertex, max: &Vertex) {
    let (x0, y0) = (min.pos.x.round(), min.pos.y.round());
    let (x1, y1) = (max.pos.x.round(), max.pos.y.round());
    let from_x = (x0.max(clip.x0 as f32)) as usize;
    let from_y = (y0.max(clip.y0 as f32)) as usize;
    let to_x = (x1.max(0.0) as usize).min(clip.x1);
    let to_y = (y1.max(0.0) as usize).min(clip.y1);
    if from_x >= to_x || from_y >= to_y {
        return;
    }
    if min.uv == max.uv {
        let color = tint(texel(texture, min.uv.x, min.uv.y), min.color);
        for y in from_y..to_y {
            span(&mut frame.pixels[y * frame.width + from_x..y * frame.width + to_x], color);
        }
        return;
    }
    let [tw, th] = texture.resolution();
    let step_x = (max.uv.x - min.uv.x) * tw as f32 / (x1 - x0);
    let step_y = (max.uv.y - min.uv.y) * th as f32 / (y1 - y0);
    let (u0, v0) = (min.uv.x * tw as f32, min.uv.y * th as f32);
    let texels = texture.pixels();
    for y in from_y..to_y {
        let v = ((v0 + (y as f32 + 0.5 - y0) * step_y).max(0.0) as usize).min(th - 1);
        let line = &texels[v * tw..(v + 1) * tw];
        let row = &mut frame.pixels[y * frame.width + from_x..y * frame.width + to_x];
        let mut u = u0 + (from_x as f32 + 0.5 - x0) * step_x;
        for pixel in row {
            let texel = line[(u.max(0.0) as usize).min(tw - 1)];
            u += step_x;
            if texel != Color32::TRANSPARENT {
                *pixel = over(*pixel, tint(texel, min.color));
            }
        }
    }
}

fn texel(texture: &egui::ColorImage, u: f32, v: f32) -> Color32 {
    let [w, h] = texture.resolution();
    let x = ((u * w as f32) as usize).min(w - 1);
    let y = ((v * h as f32) as usize).min(h - 1);
    texture.pixels()[y * w + x]
}

fn span(pixels: &mut [u32], color: Color32) {
    match color.a() {
        255 => pixels.fill(over(0, color)),
        0 if color == Color32::TRANSPARENT => {}
        _ => pixels.iter_mut().for_each(|pixel| *pixel = over(*pixel, color)),
    }
}

fn paint_triangle(frame: &mut Frame, texture: &egui::ColorImage, clip: &Clip, a: &Vertex, b: &Vertex, c: &Vertex) {
    let area = (b.pos.x - a.pos.x) * (c.pos.y - a.pos.y) - (b.pos.y - a.pos.y) * (c.pos.x - a.pos.x);
    if area == 0.0 || !area.is_finite() {
        return;
    }
    let (b, c) = if area < 0.0 { (c, b) } else { (b, c) };
    let area = area.abs();
    let top = a.pos.y.min(b.pos.y).min(c.pos.y).max(clip.y0 as f32);
    let bottom = a.pos.y.max(b.pos.y).max(c.pos.y).min(clip.y1 as f32);
    if top >= bottom {
        return;
    }
    let plain = (a.color == b.color && b.color == c.color && a.uv == b.uv && b.uv == c.uv).then(|| tint(texel(texture, a.uv.x, a.uv.y), a.color));
    let textured = a.uv != b.uv || b.uv != c.uv;
    let first = tint(texel(texture, a.uv.x, a.uv.y), Color32::WHITE);
    // Each edge is a function that is not negative inside. A pixel exactly on an edge
    // belongs to one of the two triangles that share it.
    let edges = [(b, c), (c, a), (a, b)].map(|(p, q)| {
        let (dx, dy) = (q.pos.x - p.pos.x, q.pos.y - p.pos.y);
        (-dy, dx, dy * p.pos.x - dx * p.pos.y, dy < 0.0 || (dy == 0.0 && dx > 0.0))
    });
    for y in (top - 0.5).ceil().max(0.0) as usize..=((bottom - 0.5).floor().max(-1.0) as isize).max(-1) as usize {
        if y >= clip.y1 {
            break;
        }
        let py = y as f32 + 0.5;
        let (mut from, mut to) = (clip.x0 as f32, clip.x1 as f32);
        for (kx, ky, k, _) in edges {
            let rest = ky * py + k;
            if kx > 0.0 {
                from = from.max((-rest / kx - 0.5).floor());
            } else if kx < 0.0 {
                to = to.min((-rest / kx - 0.5).ceil() + 1.0);
            } else if rest < 0.0 {
                to = from;
            }
        }
        if from >= to {
            continue;
        }
        let inside = |x: usize| {
            let px = x as f32 + 0.5;
            edges.iter().all(|(kx, ky, k, closed)| {
                let e = kx * px + ky * py + k;
                e > 0.0 || (e == 0.0 && *closed)
            })
        };
        let (mut from, mut to) = (from as usize, (to as usize).min(clip.x1));
        while from < to && !inside(from) {
            from += 1;
        }
        while to > from && !inside(to - 1) {
            to -= 1;
        }
        let row = &mut frame.pixels[y * frame.width + from..y * frame.width + to];
        if let Some(color) = plain {
            span(row, color);
            continue;
        }
        let weight = |(kx, ky, k, _): (f32, f32, f32, bool), x: usize| (kx * (x as f32 + 0.5) + ky * py + k) / area;
        for (i, pixel) in row.iter_mut().enumerate() {
            let w = [weight(edges[0], from + i), weight(edges[1], from + i), weight(edges[2], from + i)];
            let mix = |f: fn(&Vertex) -> f32| f(a) * w[0] + f(b) * w[1] + f(c) * w[2];
            let channel = |n: usize| {
                let v = a.color.to_array()[n] as f32 * w[0] + b.color.to_array()[n] as f32 * w[1] + c.color.to_array()[n] as f32 * w[2];
                (v + 0.5) as u8
            };
            let color = Color32::from_rgba_premultiplied(channel(0), channel(1), channel(2), channel(3));
            let texel = if textured { texel(texture, mix(|v| v.uv.x), mix(|v| v.uv.y)) } else { first };
            *pixel = over(*pixel, tint(texel, color));
        }
    }
}
