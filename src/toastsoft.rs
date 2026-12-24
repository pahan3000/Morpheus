//! A tiny CPU renderer for egui, used by the Wayland overlay pop-up (`toastwl.rs`).
//!
//! The layer-shell surface that sits above a fullscreen game has no GL / Vulkan context behind it, so the
//! card is painted by egui as usual (`toast::paint`), tessellated, and the triangles are rasterised here into
//! a premultiplied BGRA buffer (Wayland's `Argb8888`). Only what the card needs: textured / vertex-coloured
//! triangles, clip rectangles, bilinear sampling and premultiplied "over" blending, which is what egui's own
//! shaders do in gamma space.

use std::collections::HashMap;

use eframe::egui::{self, epaint::Primitive, Color32, Pos2, Rect, TextureId, Vec2};

struct Tex {
    w: usize,
    h: usize,
    px: Vec<Color32>,
    linear: bool,
}

pub struct SoftRenderer {
    ctx: egui::Context,
    tex: HashMap<TextureId, Tex>,
}

impl Default for SoftRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftRenderer {
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx); // the same face as in the window
        Self { ctx, tex: HashMap::new() }
    }

    fn apply(&mut self, id: TextureId, d: &egui::epaint::ImageDelta) {
        let egui::ImageData::Color(img) = &d.image;
        let (w, h) = (img.size[0], img.size[1]);
        let linear = d.options.magnification == egui::TextureFilter::Linear;
        match d.pos {
            None => {
                self.tex.insert(id, Tex { w, h, px: img.pixels.clone(), linear });
            }
            Some([x0, y0]) => {
                if let Some(t) = self.tex.get_mut(&id) {
                    for row in 0..h {
                        let dy = y0 + row;
                        if dy >= t.h {
                            break;
                        }
                        let n = w.min(t.w.saturating_sub(x0));
                        t.px[dy * t.w + x0..dy * t.w + x0 + n].copy_from_slice(&img.pixels[row * w..row * w + n]);
                    }
                }
            }
        }
    }

    /// Runs `contents` as the whole content of a `size` (points) screen at `ppp` pixels per point and returns
    /// the picture as premultiplied BGRA bytes, `(size * ppp)` pixels, top row first.
    pub fn render(&mut self, size: Vec2, ppp: f32, time: f64, contents: impl FnOnce(&mut egui::Ui)) -> (usize, usize, Vec<u8>) {
        let (w, h) = ((size.x * ppp).round() as usize, (size.y * ppp).round() as usize);
        self.ctx.set_pixels_per_point(ppp);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(time), ..Default::default() };
        let mut contents = Some(contents);
        let full = self.ctx.run(raw, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                if let Some(c) = contents.take() {
                    c(ui);
                }
            });
        });
        for (id, d) in &full.textures_delta.set {
            self.apply(*id, d);
        }
        let prims = self.ctx.tessellate(full.shapes, full.pixels_per_point);
        let mut buf = vec![0u8; w * h * 4];
        for cp in &prims {
            let Primitive::Mesh(mesh) = &cp.primitive else { continue };
            let Some(tex) = self.tex.get(&mesh.texture_id) else { continue };
            let clip = (
                (cp.clip_rect.min.x * ppp).floor().max(0.0) as i32,
                (cp.clip_rect.min.y * ppp).floor().max(0.0) as i32,
                (cp.clip_rect.max.x * ppp).ceil().min(w as f32) as i32,
                (cp.clip_rect.max.y * ppp).ceil().min(h as f32) as i32,
            );
            for tri in mesh.indices.chunks_exact(3) {
                let v = [&mesh.vertices[tri[0] as usize], &mesh.vertices[tri[1] as usize], &mesh.vertices[tri[2] as usize]];
                raster(&mut buf, w, clip, tex, ppp, v);
            }
        }
        for id in &full.textures_delta.free {
            self.tex.remove(id);
        }
        (w, h, buf)
    }
}

fn edge(a: (f32, f32), b: (f32, f32), p: (f32, f32)) -> f32 {
    (p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)
}

fn sample(t: &Tex, u: f32, v: f32) -> [f32; 4] {
    let px = |x: i64, y: i64| -> [f32; 4] {
        let c = t.px[(y.clamp(0, t.h as i64 - 1) as usize) * t.w + x.clamp(0, t.w as i64 - 1) as usize];
        [c.r() as f32, c.g() as f32, c.b() as f32, c.a() as f32]
    };
    let (fx, fy) = (u * t.w as f32, v * t.h as f32);
    if !t.linear {
        return px(fx.floor() as i64, fy.floor() as i64);
    }
    let (fx, fy) = (fx - 0.5, fy - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let (x0, y0) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (px(x0, y0), px(x0 + 1, y0), px(x0, y0 + 1), px(x0 + 1, y0 + 1));
    let mut o = [0.0; 4];
    for i in 0..4 {
        let top = a[i] + (b[i] - a[i]) * tx;
        let bot = c[i] + (d[i] - c[i]) * tx;
        o[i] = top + (bot - top) * ty;
    }
    o
}

fn raster(buf: &mut [u8], width: usize, clip: (i32, i32, i32, i32), tex: &Tex, ppp: f32, v: [&egui::epaint::Vertex; 3]) {
    let p = [(v[0].pos.x * ppp, v[0].pos.y * ppp), (v[1].pos.x * ppp, v[1].pos.y * ppp), (v[2].pos.x * ppp, v[2].pos.y * ppp)];
    let area = edge(p[0], p[1], p[2]);
    if area.abs() < 1e-6 {
        return;
    }
    let min_x = (p[0].0.min(p[1].0).min(p[2].0).floor() as i32).max(clip.0);
    let min_y = (p[0].1.min(p[1].1).min(p[2].1).floor() as i32).max(clip.1);
    let max_x = (p[0].0.max(p[1].0).max(p[2].0).ceil() as i32).min(clip.2);
    let max_y = (p[0].1.max(p[1].1).max(p[2].1).ceil() as i32).min(clip.3);
    let c: Vec<[f32; 4]> = v.iter().map(|x| [x.color.r() as f32, x.color.g() as f32, x.color.b() as f32, x.color.a() as f32]).collect();
    let inv = 1.0 / area;
    for y in min_y..max_y {
        for x in min_x..max_x {
            let q = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = edge(p[1], p[2], q) * inv;
            let w1 = edge(p[2], p[0], q) * inv;
            let w2 = edge(p[0], p[1], q) * inv;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let u = w0 * v[0].uv.x + w1 * v[1].uv.x + w2 * v[2].uv.x;
            let vv = w0 * v[0].uv.y + w1 * v[1].uv.y + w2 * v[2].uv.y;
            let t = sample(tex, u, vv);
            let mut s = [0.0f32; 4];
            for i in 0..4 {
                let vc = w0 * c[0][i] + w1 * c[1][i] + w2 * c[2][i];
                s[i] = t[i] * vc / 255.0;
            }
            let o = (y as usize * width + x as usize) * 4;
            let ia = 1.0 - s[3] / 255.0;
            // buffer is B, G, R, A
            buf[o] = (s[2] + buf[o] as f32 * ia).round().min(255.0) as u8;
            buf[o + 1] = (s[1] + buf[o + 1] as f32 * ia).round().min(255.0) as u8;
            buf[o + 2] = (s[0] + buf[o + 2] as f32 * ia).round().min(255.0) as u8;
            buf[o + 3] = (s[3] + buf[o + 3] as f32 * ia).round().min(255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toast;
    use std::time::Duration;

    #[test]
    fn the_card_is_drawn_without_a_gpu() {
        let mut r = SoftRenderer::new();
        let t = toast::sample();
        let total = Duration::from_millis(5000);
        // Mid-way: fully faded in. The card has a picture background, so it is opaque near its middle.
        let (w, h, buf) = r.render(toast::CARD, 1.0, 1.0, |ui| toast::paint(ui, &t, Duration::from_millis(1500), total));
        assert_eq!((w, h), (550, 92));
        let alpha = |x: usize, y: usize| buf[(y * w + x) * 4 + 3];
        assert!(alpha(275, 46) > 200, "middle of the card is drawn");
        assert_eq!(alpha(0, 0), 0, "the rounded corner stays transparent");
        // Some of the text pixels differ from the background: the card is not just a flat picture.
        let lit = (98..380).flat_map(|x| (10..60).map(move |y| (x, y))).filter(|&(x, y)| buf[(y * w + x) * 4 + 2] > 200).count();
        assert!(lit > 50, "title text is drawn ({lit})");
        if let Ok(p) = std::env::var("MORPHEUS_TOAST_PNG") {
            let mut rgba = Vec::with_capacity(buf.len());
            for px in buf.chunks_exact(4) {
                rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
            image::save_buffer(p, &rgba, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
        }
        // Scaled output keeps the same picture, just more pixels.
        let (w2, h2, _) = r.render(toast::CARD, 2.0, 1.1, |ui| toast::paint(ui, &t, Duration::from_millis(1500), total));
        assert_eq!((w2, h2), (1100, 184));
    }
}
