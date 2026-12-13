//! Immediate-mode 2D overlay: colored and gradient rectangles, 8×8 bitmap
//! text (fixed-width or proportional), smooth TrueType text
//! ([`Ui::load_font`]) and images ([`Ui::add_image`]).
//!
//! Fill [`Ui`] every frame (it's cleared after rendering). Coordinates are
//! physical pixels with the origin at the top-left. Colors are sRGB RGBA.

use bytemuck::{Pod, Zeroable};
use glam::Vec2;
use std::collections::HashMap;
use std::sync::Arc;

pub type Color = [f32; 4];

pub const WHITE: Color = [1.0, 1.0, 1.0, 1.0];
pub const BLACK: Color = [0.0, 0.0, 0.0, 1.0];

/// Atlas: 16×8 grid of 8×8 glyphs (ASCII 0..128). Glyph 0 is solid white.
pub(crate) const ATLAS_W: u32 = 128;
pub(crate) const ATLAS_H: u32 = 64;
/// Size of the RGBA atlas that holds fonts and images once either is used.
/// The bitmap atlas sits in its top-left corner. Images fill the rows from
/// [`ATLAS_H`] to [`GLYPH_TOP`]; rasterized glyphs fill the rest and are
/// recycled when it runs out.
pub(crate) const DYN_ATLAS: u32 = 2048;
const GLYPH_TOP: u32 = 1280;

/// A font loaded with [`Ui::load_font`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FontId(u32);

/// An image added with [`Ui::add_image`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageId(u32);

#[derive(Debug, Clone, Copy)]
struct Region {
    uv0: [f32; 2],
    uv1: [f32; 2],
    w: f32,
    h: f32,
}

#[derive(Debug, Clone, Copy)]
struct Glyph {
    region: Option<Region>,
    xmin: f32,
    ymax: f32,
    advance: f32,
}

/// Rows of rectangles, left to right, top to bottom, inside a band.
#[derive(Debug, Clone, Copy)]
struct Shelf {
    x: u32,
    y: u32,
    row: u32,
    top: u32,
    bottom: u32,
}

impl Shelf {
    fn new(top: u32, bottom: u32) -> Self {
        Self { x: 0, y: top, row: 0, top, bottom }
    }
    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (w, h) = (w + 1, h + 1); // a gap so linear filtering never bleeds
        if w > DYN_ATLAS {
            return None;
        }
        if self.x + w > DYN_ATLAS {
            self.x = 0;
            self.y += self.row;
            self.row = 0;
        }
        if self.y + h > self.bottom {
            return None;
        }
        let at = (self.x, self.y);
        self.x += w;
        self.row = self.row.max(h);
        Some(at)
    }
    fn reset(&mut self) {
        *self = Self::new(self.top, self.bottom);
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct UiVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

#[derive(Default, Clone)]
pub struct Ui {
    pub(crate) vertices: Vec<UiVertex>,
    size: Vec2,
    /// Space letters by their actual width instead of a fixed cell (off by
    /// default). Affects [`Ui::text`] and [`Ui::measure`].
    pub proportional: bool,
    /// The font used by [`Ui::text`] and friends; `None` uses the 8×8 bitmap
    /// font. With a font, `size` is the font's pixel size (em height).
    pub font: Option<FontId>,
    fonts: Vec<Arc<fontdue::Font>>,
    /// RGBA pixels of the dynamic atlas, created on first font or image.
    pub(crate) atlas: Option<Vec<u8>>,
    /// Bumped whenever atlas pixels change, so the renderer re-uploads.
    pub(crate) atlas_version: u64,
    glyphs: HashMap<(u32, char, u32), Glyph>,
    images: Vec<Region>,
    image_shelf: Option<Shelf>,
    glyph_shelf: Option<Shelf>,
}

impl std::fmt::Debug for Ui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ui").field("vertices", &self.vertices.len()).field("size", &self.size).field("font", &self.font).finish()
    }
}

/// Leftmost set column and width (in font pixels) of each ASCII glyph.
fn glyph_metrics() -> &'static [(u8, u8); 128] {
    static METRICS: std::sync::OnceLock<[(u8, u8); 128]> = std::sync::OnceLock::new();
    METRICS.get_or_init(|| {
        use font8x8::{UnicodeFonts, BASIC_FONTS};
        let mut m = [(0u8, 8u8); 128];
        for (code, slot) in m.iter_mut().enumerate() {
            let Some(glyph) = char::from_u32(code as u32).and_then(|c| BASIC_FONTS.get(c)) else { continue };
            let bits = glyph.iter().fold(0u8, |a, b| a | b);
            if bits == 0 {
                *slot = (0, 4); // space and blanks
                continue;
            }
            let left = bits.trailing_zeros() as u8;
            let right = 7 - bits.leading_zeros() as u8;
            *slot = (left, right - left + 1);
        }
        m
    })
}

impl Ui {
    /// Screen size in pixels (set by the engine each frame).
    pub fn size(&self) -> Vec2 {
        self.size
    }
    pub fn set_size(&mut self, size: Vec2) {
        self.size = size;
    }
    pub fn clear(&mut self) {
        self.vertices.clear();
    }

    /// Vertices queued this frame (6 per rectangle, glyph or image); handy
    /// for tests of drawing code.
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Size of the texture the uvs refer to.
    fn atlas_dims(&self) -> Vec2 {
        if self.atlas.is_some() {
            Vec2::splat(DYN_ATLAS as f32)
        } else {
            Vec2::new(ATLAS_W as f32, ATLAS_H as f32)
        }
    }

    /// Create the dynamic atlas (with the bitmap atlas in its corner) and
    /// move the uvs of anything already drawn this frame onto it.
    fn ensure_atlas(&mut self) {
        if self.atlas.is_some() {
            return;
        }
        let n = DYN_ATLAS as usize;
        let mut px = vec![0u8; n * n * 4];
        let small = build_atlas();
        for row in 0..ATLAS_H as usize {
            let src = &small[row * ATLAS_W as usize * 4..(row + 1) * ATLAS_W as usize * 4];
            px[row * n * 4..row * n * 4 + src.len()].copy_from_slice(src);
        }
        self.atlas = Some(px);
        let (sx, sy) = (ATLAS_W as f32 / DYN_ATLAS as f32, ATLAS_H as f32 / DYN_ATLAS as f32);
        for v in &mut self.vertices {
            v.uv = [v.uv[0] * sx, v.uv[1] * sy];
        }
        self.image_shelf = Some(Shelf::new(ATLAS_H, GLYPH_TOP));
        self.glyph_shelf = Some(Shelf::new(GLYPH_TOP, DYN_ATLAS));
        self.atlas_version += 1;
    }

    /// Copy `w`×`h` RGBA pixels into the atlas at (x, y) and return their uvs.
    fn blit(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: &[u8]) -> Region {
        let n = DYN_ATLAS as usize;
        let atlas = self.atlas.as_mut().expect("atlas exists");
        for row in 0..h as usize {
            let dst = ((y as usize + row) * n + x as usize) * 4;
            atlas[dst..dst + w as usize * 4].copy_from_slice(&rgba[row * w as usize * 4..(row + 1) * w as usize * 4]);
        }
        self.atlas_version += 1;
        let d = DYN_ATLAS as f32;
        Region { uv0: [x as f32 / d, y as f32 / d], uv1: [(x + w) as f32 / d, (y + h) as f32 / d], w: w as f32, h: h as f32 }
    }

    /// Load a TrueType or OpenType font. Select it with [`Ui::font`].
    pub fn load_font(&mut self, ttf: &[u8]) -> anyhow::Result<FontId> {
        let font = fontdue::Font::from_bytes(ttf, fontdue::FontSettings::default()).map_err(|e| anyhow::anyhow!("font: {e}"))?;
        self.fonts.push(Arc::new(font));
        Ok(FontId(self.fonts.len() as u32 - 1))
    }

    /// Add an RGBA8 image (`w`×`h`, rows top to bottom). Draw it with
    /// [`Ui::image`]. Images stay for the life of the `Ui`.
    pub fn add_image(&mut self, rgba: &[u8], w: u32, h: u32) -> anyhow::Result<ImageId> {
        anyhow::ensure!(rgba.len() == (w * h * 4) as usize, "image: expected {} bytes, got {}", w * h * 4, rgba.len());
        self.ensure_atlas();
        let (x, y) = self.image_shelf.as_mut().unwrap().alloc(w, h).ok_or_else(|| anyhow::anyhow!("image atlas is full"))?;
        let r = self.blit(x, y, w, h, rgba);
        self.images.push(r);
        Ok(ImageId(self.images.len() as u32 - 1))
    }

    /// Pixel size of an image as added.
    pub fn image_size(&self, id: ImageId) -> Vec2 {
        self.images.get(id.0 as usize).map_or(Vec2::ZERO, |r| Vec2::new(r.w, r.h))
    }

    /// Draw an image stretched to the rectangle, multiplied by `tint`.
    pub fn image(&mut self, id: ImageId, x: f32, y: f32, w: f32, h: f32, tint: Color) {
        if let Some(r) = self.images.get(id.0 as usize).copied() {
            self.quad(x, y, w, h, r.uv0, r.uv1, tint);
        }
    }

    /// Distance between baselines for text at `size`.
    pub fn line_height(&self, size: f32) -> f32 {
        match self.font_ref() {
            Some(f) => f.horizontal_line_metrics(size.round().max(1.0)).map_or(size * 1.2, |m| m.new_line_size),
            None => size,
        }
    }

    fn font_ref(&self) -> Option<&Arc<fontdue::Font>> {
        self.font.and_then(|f| self.fonts.get(f.0 as usize))
    }

    /// The glyph for `ch` at pixel size `px`, rasterized into the atlas the
    /// first time. Characters the font lacks fall back to '?'.
    fn glyph(&mut self, ch: char, px: u32) -> Option<Glyph> {
        let fid = self.font?.0;
        let font = self.fonts.get(fid as usize)?.clone();
        let ch = if ch == ' ' || font.lookup_glyph_index(ch) != 0 { ch } else { '?' };
        if let Some(g) = self.glyphs.get(&(fid, ch, px)) {
            return Some(*g);
        }
        let (m, cov) = font.rasterize(ch, px as f32);
        let mut g = Glyph { region: None, xmin: m.xmin as f32, ymax: (m.height as i32 + m.ymin) as f32, advance: m.advance_width };
        if m.width > 0 && m.height > 0 {
            self.ensure_atlas();
            let (w, h) = (m.width as u32, m.height as u32);
            let spot = match self.glyph_shelf.as_mut().unwrap().alloc(w, h) {
                Some(at) => Some(at),
                None => {
                    // Out of room: start the glyph band over.
                    self.glyphs.clear();
                    self.glyph_shelf.as_mut().unwrap().reset();
                    self.glyph_shelf.as_mut().unwrap().alloc(w, h)
                }
            };
            if let Some((x, y)) = spot {
                let rgba: Vec<u8> = cov.iter().flat_map(|&a| [255, 255, 255, a]).collect();
                g.region = Some(self.blit(x, y, w, h, &rgba));
            }
        }
        self.glyphs.insert((fid, ch, px), g);
        Some(g)
    }

    #[allow(clippy::too_many_arguments)]
    fn quad(&mut self, x: f32, y: f32, w: f32, h: f32, uv0: [f32; 2], uv1: [f32; 2], color: Color) {
        let v = |px, py, u, v| UiVertex { pos: [px, py], uv: [u, v], color };
        let (a, b, c, d) = (
            v(x, y, uv0[0], uv0[1]),
            v(x + w, y, uv1[0], uv0[1]),
            v(x + w, y + h, uv1[0], uv1[1]),
            v(x, y + h, uv0[0], uv1[1]),
        );
        self.vertices.extend_from_slice(&[a, b, c, a, c, d]);
    }

    /// Filled rectangle.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        let d = self.atlas_dims();
        let c = [4.0 / d.x, 4.0 / d.y];
        self.quad(x, y, w, h, c, c, color);
    }

    /// Rectangle filled with a vertical gradient (`top` to `bottom`).
    pub fn rect_gradient(&mut self, x: f32, y: f32, w: f32, h: f32, top: Color, bottom: Color) {
        self.gradient_quad(x, y, w, h, [top, top, bottom, bottom]);
    }

    /// Rectangle filled with a horizontal gradient (`left` to `right`).
    pub fn rect_gradient_h(&mut self, x: f32, y: f32, w: f32, h: f32, left: Color, right: Color) {
        self.gradient_quad(x, y, w, h, [left, right, right, left]);
    }

    /// Corners clockwise from the top-left.
    fn gradient_quad(&mut self, x: f32, y: f32, w: f32, h: f32, colors: [Color; 4]) {
        let d = self.atlas_dims();
        let uv = [4.0 / d.x, 4.0 / d.y];
        let v = |px, py, color| UiVertex { pos: [px, py], uv, color };
        let (a, b, c, d) = (v(x, y, colors[0]), v(x + w, y, colors[1]), v(x + w, y + h, colors[2]), v(x, y + h, colors[3]));
        self.vertices.extend_from_slice(&[a, b, c, a, c, d]);
    }

    /// Rectangle outline.
    pub fn rect_outline(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, color: Color) {
        self.rect(x, y, w, t, color);
        self.rect(x, y + h - t, w, t, color);
        self.rect(x, y + t, t, h - 2.0 * t, color);
        self.rect(x + w - t, y + t, t, h - 2.0 * t, color);
    }

    /// Width in pixels of `text` drawn at glyph height `size` in fixed-width
    /// cells (see [`Ui::measure`] for the width with the current spacing).
    pub fn text_width(text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size
    }

    /// Width in pixels of `text` at glyph height `size`, honoring
    /// [`Ui::proportional`].
    pub fn measure(&self, text: &str, size: f32) -> f32 {
        if let Some(font) = self.font_ref() {
            let px = size.round().max(1.0);
            return text
                .chars()
                .map(|ch| {
                    let ch = if ch == ' ' || font.lookup_glyph_index(ch) != 0 { ch } else { '?' };
                    font.metrics(ch, px).advance_width
                })
                .sum();
        }
        if !self.proportional {
            return Self::text_width(text, size);
        }
        let m = glyph_metrics();
        let px = size / 8.0;
        text.chars().map(|ch| (m[Self::code(ch) as usize].1 as f32 + 1.0) * px).sum()
    }

    fn code(ch: char) -> u32 {
        if (ch as u32) < 128 {
            ch as u32
        } else {
            b'?' as u32
        }
    }

    /// Draw text with its top-left at (x, y). Returns the width drawn.
    pub fn text(&mut self, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
        if self.font_ref().is_some() {
            return self.text_ttf(x, y, size, color, text);
        }
        let d = self.atlas_dims();
        let gw = 8.0 / d.x;
        let gh = 8.0 / d.y;
        let m = glyph_metrics();
        let px = size / 8.0;
        let mut cx = x;
        for ch in text.chars() {
            let code = Self::code(ch);
            let (col, row) = ((code % 16) as f32, (code / 16) as f32);
            let (left, width) = if self.proportional { m[code as usize] } else { (0, 8) };
            if ch != ' ' {
                // Draw the whole cell, shifted so the glyph's ink starts at cx.
                self.quad(cx - left as f32 * px, y, size, size, [col * gw, row * gh], [(col + 1.0) * gw, (row + 1.0) * gh], color);
            }
            cx += if self.proportional { (width as f32 + 1.0) * px } else { size };
        }
        cx - x
    }

    fn text_ttf(&mut self, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
        let pxs = size.round().max(1.0) as u32;
        let ascent = self.font_ref().and_then(|f| f.horizontal_line_metrics(pxs as f32)).map_or(size * 0.8, |m| m.ascent);
        let baseline = (y + ascent).round();
        let mut pen = x;
        for ch in text.chars() {
            let Some(g) = self.glyph(ch, pxs) else { continue };
            if let Some(r) = g.region {
                self.quad((pen + g.xmin).round(), baseline - g.ymax, r.w, r.h, r.uv0, r.uv1, color);
            }
            pen += g.advance;
        }
        pen - x
    }

    /// Text with a dark drop shadow, for readability over the 3D scene.
    pub fn text_shadow(&mut self, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
        let o = if self.font.is_some() { (size / 16.0).max(1.0).round() } else { (size / 8.0).max(1.0) };
        self.text(x + o, y + o, size, [0.0, 0.0, 0.0, color[3] * 0.8], text);
        self.text(x, y, size, color, text)
    }

    /// Shadowed text horizontally centered on `cx`.
    pub fn text_centered(&mut self, cx: f32, y: f32, size: f32, color: Color, text: &str) {
        let w = self.measure(text, size);
        self.text_shadow(cx - w * 0.5, y, size, color, text);
    }

    /// Shadowed text whose right edge is at `rx`.
    pub fn text_right(&mut self, rx: f32, y: f32, size: f32, color: Color, text: &str) {
        let w = self.measure(text, size);
        self.text_shadow(rx - w, y, size, color, text);
    }
}

/// RGBA8 pixels of the glyph atlas.
pub(crate) fn build_atlas() -> Vec<u8> {
    use font8x8::{UnicodeFonts, BASIC_FONTS};
    let mut px = vec![0u8; (ATLAS_W * ATLAS_H * 4) as usize];
    for code in 0u32..128 {
        let glyph = if code == 0 { [0xFF; 8] } else { BASIC_FONTS.get(char::from_u32(code).unwrap()).unwrap_or([0; 8]) };
        let (gx, gy) = ((code % 16) * 8, (code / 16) * 8);
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..8 {
                if bits & (1 << col) != 0 {
                    let i = (((gy + row as u32) * ATLAS_W + gx + col) * 4) as usize;
                    px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proportional_text_is_narrower_and_measured_consistently() {
        let mut ui = Ui::default();
        let fixed = ui.measure("Hill", 16.0);
        assert_eq!(fixed, 64.0);
        ui.proportional = true;
        let prop = ui.measure("Hill", 16.0);
        assert!(prop < fixed * 0.85, "{prop} vs {fixed}");
        // "i" and "l" are narrow, "W" is wide.
        assert!(ui.measure("i", 16.0) < ui.measure("W", 16.0));
        // text() advances exactly by measure().
        let drawn = ui.text(0.0, 0.0, 16.0, WHITE, "Hill");
        assert!((drawn - prop).abs() < 1e-3);
    }

    #[test]
    fn gradients_color_their_corners() {
        let mut ui = Ui::default();
        ui.rect_gradient(0.0, 0.0, 10.0, 10.0, [1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]);
        let top = ui.vertices.iter().find(|v| v.pos == [0.0, 0.0]).unwrap();
        let bottom = ui.vertices.iter().find(|v| v.pos == [0.0, 10.0]).unwrap();
        assert_eq!(top.color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(bottom.color, [0.0, 0.0, 1.0, 1.0]);
    }

    const FONT: &[u8] = include_bytes!("../tests/assets/BarlowCondensed-Medium.ttf");

    #[test]
    fn bitmap_path_unchanged() {
        let mut ui = Ui::default();
        ui.text(0.0, 0.0, 8.0, WHITE, "H");
        assert_eq!(ui.vertices[0].uv, [0.5, 0.5]);
        assert_eq!(ui.vertices[2].uv, [0.5625, 0.625]);
        assert_eq!(ui.vertices[0].pos, [0.0, 0.0]);
        assert_eq!(ui.vertices[2].pos, [8.0, 8.0]);
    }

    #[test]
    fn font_text_measures_wider_for_longer_text() {
        let mut ui = Ui::default();
        let f = ui.load_font(FONT).unwrap();
        ui.font = Some(f);
        let one = ui.measure("W", 20.0);
        let two = ui.measure("WW", 20.0);
        assert!(two > one * 1.8, "{one} {two}");
        assert_ne!(ui.measure("Hill", 20.0), Ui::text_width("Hill", 20.0));
        let drawn = ui.text(0.0, 0.0, 20.0, WHITE, "Hill");
        assert!((drawn - ui.measure("Hill", 20.0)).abs() < 1e-3);
        assert!(ui.line_height(20.0) > 18.0);
    }

    #[test]
    fn glyph_cache_reuses_entries() {
        let mut ui = Ui::default();
        ui.font = Some(ui.load_font(FONT).unwrap());
        ui.text(0.0, 0.0, 24.0, WHITE, "Zone");
        let v = ui.atlas_version;
        ui.clear();
        ui.text(10.0, 10.0, 24.0, WHITE, "Zone");
        assert_eq!(ui.atlas_version, v);
        ui.text(10.0, 10.0, 31.0, WHITE, "Zone");
        assert!(ui.atlas_version > v, "new size rasterizes new glyphs");
    }

    #[test]
    fn missing_glyph_does_not_panic() {
        let mut ui = Ui::default();
        ui.font = Some(ui.load_font(FONT).unwrap());
        let w = ui.text(0.0, 0.0, 16.0, WHITE, "\u{451}\u{436}\u{1F600}");
        assert!(w.is_finite());
    }

    #[test]
    fn image_draws_six_vertices_with_its_pixels() {
        let mut ui = Ui::default();
        let px: Vec<u8> = (0..4 * 4).flat_map(|_| [10u8, 200, 30, 255]).collect();
        let id = ui.add_image(&px, 4, 4).unwrap();
        assert_eq!(ui.image_size(id), Vec2::new(4.0, 4.0));
        ui.image(id, 5.0, 6.0, 40.0, 40.0, WHITE);
        assert_eq!(ui.vertices.len(), 6);
        let uv = ui.vertices[0].uv;
        let atlas = ui.atlas.as_ref().unwrap();
        let (x, y) = ((uv[0] * DYN_ATLAS as f32) as usize, (uv[1] * DYN_ATLAS as f32) as usize);
        let i = (y * DYN_ATLAS as usize + x) * 4;
        assert_eq!(&atlas[i..i + 4], &[10, 200, 30, 255]);
    }

    #[test]
    fn solid_rects_stay_solid_after_atlas_grows() {
        let mut ui = Ui::default();
        ui.rect(0.0, 0.0, 1.0, 1.0, WHITE);
        ui.add_image(&[0u8; 16], 2, 2).unwrap();
        ui.rect(0.0, 0.0, 1.0, 1.0, WHITE);
        let atlas = ui.atlas.as_ref().unwrap();
        for v in [ui.vertices[0], ui.vertices[6]] {
            let (x, y) = ((v.uv[0] * DYN_ATLAS as f32) as usize, (v.uv[1] * DYN_ATLAS as f32) as usize);
            let i = (y * DYN_ATLAS as usize + x) * 4;
            assert_eq!(atlas[i + 3], 255, "uv {:?} not on the solid texel", v.uv);
        }
    }

    #[test]
    fn vertex_count_counts_quads() {
        let mut ui = Ui::default();
        assert_eq!(ui.vertex_count(), 0);
        ui.rect(0.0, 0.0, 1.0, 1.0, WHITE);
        assert_eq!(ui.vertex_count(), 6);
    }
}
