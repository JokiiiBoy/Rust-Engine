//! Immediate-mode 2D overlay: colored rectangles and 8×8 bitmap text.
//!
//! Fill [`Ui`] every frame (it's cleared after rendering). Coordinates are
//! physical pixels with the origin at the top-left. Colors are sRGB RGBA.

use bytemuck::{Pod, Zeroable};
use glam::Vec2;

pub type Color = [f32; 4];

pub const WHITE: Color = [1.0, 1.0, 1.0, 1.0];
pub const BLACK: Color = [0.0, 0.0, 0.0, 1.0];

/// Atlas: 16×8 grid of 8×8 glyphs (ASCII 0..128). Glyph 0 is solid white.
pub(crate) const ATLAS_W: u32 = 128;
pub(crate) const ATLAS_H: u32 = 64;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct UiVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

#[derive(Debug, Default, Clone)]
pub struct Ui {
    pub(crate) vertices: Vec<UiVertex>,
    size: Vec2,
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
        let c = [4.0 / ATLAS_W as f32, 4.0 / ATLAS_H as f32];
        self.quad(x, y, w, h, c, c, color);
    }

    /// Rectangle outline.
    pub fn rect_outline(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, color: Color) {
        self.rect(x, y, w, t, color);
        self.rect(x, y + h - t, w, t, color);
        self.rect(x, y + t, t, h - 2.0 * t, color);
        self.rect(x + w - t, y + t, t, h - 2.0 * t, color);
    }

    /// Width in pixels of `text` drawn at glyph height `size`.
    pub fn text_width(text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size
    }

    /// Draw text with its top-left at (x, y). Returns the width drawn.
    pub fn text(&mut self, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
        let gw = 8.0 / ATLAS_W as f32;
        let gh = 8.0 / ATLAS_H as f32;
        let mut cx = x;
        for ch in text.chars() {
            let code = if (ch as u32) < 128 { ch as u32 } else { b'?' as u32 };
            if ch != ' ' {
                let (col, row) = ((code % 16) as f32, (code / 16) as f32);
                self.quad(cx, y, size, size, [col * gw, row * gh], [(col + 1.0) * gw, (row + 1.0) * gh], color);
            }
            cx += size;
        }
        cx - x
    }

    /// Text with a dark drop shadow, for readability over the 3D scene.
    pub fn text_shadow(&mut self, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
        let o = (size / 8.0).max(1.0);
        self.text(x + o, y + o, size, [0.0, 0.0, 0.0, color[3] * 0.8], text);
        self.text(x, y, size, color, text)
    }

    /// Shadowed text horizontally centered on `cx`.
    pub fn text_centered(&mut self, cx: f32, y: f32, size: f32, color: Color, text: &str) {
        self.text_shadow(cx - Self::text_width(text, size) * 0.5, y, size, color, text);
    }

    /// Shadowed text whose right edge is at `rx`.
    pub fn text_right(&mut self, rx: f32, y: f32, size: f32, color: Color, text: &str) {
        self.text_shadow(rx - Self::text_width(text, size), y, size, color, text);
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
