//! Small anti-aliased renderer on top of GDI.
//!
//! GDI has no alpha channel and does not anti-alias shapes, so every image is drawn at `SS`x
//! the final size twice, once on black and once on white. The difference between both gives
//! the exact coverage (alpha) of each pixel, the black pass gives the premultiplied color, and
//! averaging each `SS`x`SS` block smooths the edges (see [`combine`]).

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, CreateBitmap, CreateFontW, CreatePen,
    CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    DrawTextW, EnumFontFamiliesExW, FW_BOLD, FW_NORMAL, GdiFlush, GetDC, IntersectClipRect,
    LOGFONTW, NULL_BRUSH, NULL_PEN, OUT_DEFAULT_PRECIS, PS_INSIDEFRAME, PS_SOLID, Polygon,
    ReleaseDC, RoundRect, SelectClipRgn, SetBkMode, SetTextColor, TEXTMETRICW, TRANSPARENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};

use crate::gdi::{Dib, GdiObject, Icon, MemDc};

/// Supersampling factor.
const SS: i32 = 4;
const SS_F: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    fn colorref(self) -> u32 {
        u32::from(self.0) | u32::from(self.1) << 8 | u32::from(self.2) << 16
    }

    /// Blend toward `other` by `t` (0 = self, 1 = other).
    pub fn mix(self, other: Self, t: f32) -> Self {
        let m = |a: u8, b: u8| channel(f32::from(a) + (f32::from(b) - f32::from(a)) * t);
        Self(m(self.0, other.0), m(self.1, other.1), m(self.2, other.2))
    }
}

/// Rounds and clamps to a color channel.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 first"
)]
fn channel(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// A box in final pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// The same box with every coordinate multiplied by `k` (96-DPI units to pixels).
    pub fn scaled(self, k: f32) -> Self {
        Self::new(self.x * k, self.y * k, self.w * k, self.h * k)
    }
}

pub struct Font<'a> {
    pub face: &'a str,
    /// Em height in final pixels.
    pub px: f32,
    pub bold: bool,
}

/// A final-pixel coordinate in supersampled device units.
#[expect(
    clippy::cast_possible_truncation,
    reason = "coordinates are at most a few thousand pixels"
)]
fn ss(v: f32) -> i32 {
    (v * SS_F).round() as i32
}

/// Pixel size from a layout value (rounded up).
#[expect(
    clippy::cast_possible_truncation,
    reason = "sizes are at most a few thousand pixels"
)]
pub fn ceil_px(v: f32) -> i32 {
    v.ceil() as i32
}

/// A pixel size as `f32` for layout math.
#[expect(
    clippy::cast_precision_loss,
    reason = "pixel sizes are far below 2^24, where f32 is exact"
)]
pub const fn px_f32(v: i32) -> f32 {
    v as f32
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The icon font: "Segoe Fluent Icons" (Windows 11), or "Segoe MDL2 Assets" (Windows 10),
/// which uses the same code points.
pub fn icon_font() -> &'static str {
    static FONT: OnceLock<&'static str> = OnceLock::new();
    FONT.get_or_init(|| {
        if font_installed("Segoe Fluent Icons") {
            "Segoe Fluent Icons"
        } else {
            "Segoe MDL2 Assets"
        }
    })
}

fn font_installed(face: &str) -> bool {
    unsafe extern "system" fn found(
        _: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        flag: LPARAM,
    ) -> i32 {
        // SAFETY: `flag` is the address of the `bool` passed below, alive during the call.
        unsafe { *(flag as *mut bool) = true };
        0 // stop at the first match
    }
    let mut lf = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    for (dst, src) in lf.lfFaceName.iter_mut().zip(face.encode_utf16().take(31)) {
        *dst = src;
    }
    let mut is_installed = false;
    // SAFETY: the screen DC is released below; `lf` and `is_installed` outlive the
    // synchronous enumeration, and the callback only writes through the given pointer.
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        EnumFontFamiliesExW(
            dc,
            &raw const lf,
            Some(found),
            (&raw mut is_installed) as LPARAM,
            0,
        );
        ReleaseDC(std::ptr::null_mut(), dc);
    }
    is_installed
}

/// Drawing surface handed to the scene callback. Coordinates are in final pixels.
pub struct Painter<'a> {
    dc: &'a MemDc,
}

impl Painter<'_> {
    fn brush(color: Rgb) -> Option<GdiObject> {
        // SAFETY: plain value argument; the result is checked by `GdiObject::new`.
        GdiObject::new(unsafe { CreateSolidBrush(color.colorref()) })
    }

    pub fn fill_round_rect(&self, r: Rect, radius: f32, color: Rgb) {
        let Some(brush) = Self::brush(color) else {
            return;
        };
        let _brush = self.dc.select(&brush);
        let _pen = self.dc.select_stock(NULL_PEN);
        // With a null pen GDI leaves out the right/bottom edge, hence the +1.
        // SAFETY: the DC is live and has a brush and pen selected.
        unsafe {
            RoundRect(
                self.dc.handle(),
                ss(r.x),
                ss(r.y),
                ss(r.x + r.w) + 1,
                ss(r.y + r.h) + 1,
                ss(radius * 2.0),
                ss(radius * 2.0),
            );
        }
    }

    /// Rounded-rectangle outline of `stroke` pixels drawn inside the box.
    pub fn outline_round_rect(&self, r: Rect, radius: f32, stroke: f32, color: Rgb) {
        // SAFETY: plain value arguments; the result is checked by `GdiObject::new`.
        let pen = unsafe {
            CreatePen(
                PS_SOLID | PS_INSIDEFRAME,
                ss(stroke).max(1),
                color.colorref(),
            )
        };
        let Some(pen) = GdiObject::new(pen) else {
            return;
        };
        let _pen = self.dc.select(&pen);
        let _brush = self.dc.select_stock(NULL_BRUSH);
        // SAFETY: the DC is live and has a pen and brush selected.
        unsafe {
            RoundRect(
                self.dc.handle(),
                ss(r.x),
                ss(r.y),
                ss(r.x + r.w),
                ss(r.y + r.h),
                ss(radius * 2.0),
                ss(radius * 2.0),
            );
        }
    }

    /// Filled polygon, points in final pixels.
    pub fn polygon(&self, points: &[(f32, f32)], color: Rgb) {
        let pts: Vec<POINT> = points
            .iter()
            .map(|&(x, y)| POINT { x: ss(x), y: ss(y) })
            .collect();
        let (Some(brush), Ok(count)) = (Self::brush(color), i32::try_from(pts.len())) else {
            return;
        };
        let _brush = self.dc.select(&brush);
        let _pen = self.dc.select_stock(NULL_PEN);
        // SAFETY: `pts` holds `count` points and outlives the call.
        unsafe { Polygon(self.dc.handle(), pts.as_ptr(), count) };
    }

    /// Runs `f` with drawing restricted to `r`.
    pub fn clipped(&self, r: Rect, f: impl FnOnce(&Self)) {
        // SAFETY: the DC is live; the clip region is reset right after `f`.
        unsafe {
            IntersectClipRect(
                self.dc.handle(),
                ss(r.x),
                ss(r.y),
                ss(r.x + r.w),
                ss(r.y + r.h),
            );
        }
        f(self);
        // SAFETY: a null region removes the clipping.
        unsafe { SelectClipRgn(self.dc.handle(), std::ptr::null_mut()) };
    }

    /// Text centered in `r`.
    pub fn text(&self, text: &str, r: Rect, font: &Font, color: Rgb) {
        let face = wide(font.face);
        let weight = if font.bold { FW_BOLD } else { FW_NORMAL };
        // SAFETY: `face` is a NUL-terminated UTF-16 string that outlives the call; the
        // result is checked by `GdiObject::new`.
        let handle = unsafe {
            CreateFontW(
                -ss(font.px),
                0,
                0,
                0,
                i32::try_from(weight).unwrap_or(0),
                0,
                0,
                0,
                u32::from(DEFAULT_CHARSET),
                u32::from(OUT_DEFAULT_PRECIS),
                u32::from(CLIP_DEFAULT_PRECIS),
                u32::from(ANTIALIASED_QUALITY),
                0,
                face.as_ptr(),
            )
        };
        let Some(gdi_font) = GdiObject::new(handle) else {
            return;
        };
        let mut chars: Vec<u16> = text.encode_utf16().collect();
        let Ok(len) = i32::try_from(chars.len()) else {
            return;
        };
        let _font = self.dc.select(&gdi_font);
        let mut rc = RECT {
            left: ss(r.x),
            top: ss(r.y),
            right: ss(r.x + r.w),
            bottom: ss(r.y + r.h),
        };
        // SAFETY: the DC is live with a font selected; `chars` holds `len` UTF-16 units and
        // `rc` outlives the call.
        unsafe {
            SetBkMode(self.dc.handle(), i32::try_from(TRANSPARENT).unwrap_or(1));
            SetTextColor(self.dc.handle(), color.colorref());
            DrawTextW(
                self.dc.handle(),
                chars.as_mut_ptr(),
                len,
                &raw mut rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }
}

/// Renders a `w`x`h` image and returns premultiplied BGRA pixels (top-down), or `None` if GDI
/// could not allocate the drawing surfaces.
pub fn render(w: i32, h: i32, scene: impl Fn(&Painter)) -> Option<Vec<u32>> {
    let black = draw_pass(w * SS, h * SS, 0x00_00_00, &scene)?;
    let white = draw_pass(w * SS, h * SS, 0xFF_FF_FF, &scene)?;
    Some(combine(
        &black,
        &white,
        usize::try_from(w).ok()?,
        usize::try_from(h).ok()?,
    ))
}

fn draw_pass(w: i32, h: i32, background: u32, scene: &impl Fn(&Painter)) -> Option<Vec<u32>> {
    let dc = MemDc::new()?;
    let mut dib = Dib::new(w, h)?;
    dib.pixels().fill(background);
    {
        let _bitmap = dc.select(dib.bitmap());
        scene(&Painter { dc: &dc });
        // SAFETY: no arguments; makes GDI finish writing into the bitmap before we read it.
        unsafe { GdiFlush() };
    }
    Some(dib.pixels().to_vec())
}

/// Combines the black and white supersampled passes into premultiplied BGRA pixels.
///
/// For each subpixel the coverage is `255 - (white - black)` (averaged over the channels) and
/// the black pass is the premultiplied color. Each `SS`x`SS` block is averaged.
fn combine(black: &[u32], white: &[u32], width: usize, height: usize) -> Vec<u32> {
    const N: u32 = (SS * SS).unsigned_abs();
    const SS_U: usize = SS.unsigned_abs() as usize;
    let row = width * SS_U;
    let ch = |v: u32, shift: u32| (v >> shift) & 0xFF;
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (mut blue, mut green, mut red, mut cover) = (0u32, 0u32, 0u32, 0u32);
            for dy in 0..SS_U {
                for dx in 0..SS_U {
                    let i = (y * SS_U + dy) * row + x * SS_U + dx;
                    let (on_black, on_white) = (black[i], white[i]);
                    blue += ch(on_black, 0);
                    green += ch(on_black, 8);
                    red += ch(on_black, 16);
                    let diff = (ch(on_white, 0) + ch(on_white, 8) + ch(on_white, 16))
                        .saturating_sub(ch(on_black, 0) + ch(on_black, 8) + ch(on_black, 16));
                    cover += 255 - (diff / 3).min(255);
                }
            }
            let alpha = cover / N;
            let premul = |sum: u32| (sum / N).min(alpha);
            out.push(alpha << 24 | premul(red) << 16 | premul(green) << 8 | premul(blue));
        }
    }
    out
}

/// Premultiplied to straight alpha (what icons expect).
fn unpremultiply(p: u32) -> u32 {
    let a = p >> 24;
    if a == 0 {
        return 0;
    }
    let un = |v: u32| ((v & 0xFF) * 255 / a).min(255);
    a << 24 | un(p >> 16) << 16 | un(p >> 8) << 8 | un(p)
}

/// Builds an icon from premultiplied pixels.
pub fn icon(w: i32, h: i32, premultiplied: &[u32]) -> Option<Icon> {
    let mut dib = Dib::new(w, h)?;
    for (dst, &p) in dib.pixels().iter_mut().zip(premultiplied) {
        *dst = unpremultiply(p);
    }
    // SAFETY: a null bits pointer creates an uninitialized monochrome mask, which is ignored
    // for 32-bpp icons with alpha. The result is checked by `GdiObject::new`.
    let mask = GdiObject::new(unsafe { CreateBitmap(w, h, 1, 1, std::ptr::null()) })?;
    let info = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask.handle(),
        hbmColor: dib.bitmap().handle(),
    };
    // SAFETY: `info` points at two live bitmaps; the icon gets its own copies, so ours are
    // freed when `mask` and `dib` drop.
    Icon::new(unsafe { CreateIconIndirect(&raw const info) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUBPIXELS: usize = 16; // SS * SS for a 1x1 image

    #[test]
    fn fully_covered_pixel_is_opaque() {
        let red = 0x00_FF_00_00;
        let px = combine(&[red; SUBPIXELS], &[red; SUBPIXELS], 1, 1);
        assert_eq!(px, vec![0xFF_FF_00_00]);
    }

    #[test]
    fn empty_pixel_is_transparent() {
        let px = combine(&[0x00_00_00; SUBPIXELS], &[0xFF_FF_FF; SUBPIXELS], 1, 1);
        assert_eq!(px, vec![0]);
    }

    #[test]
    fn half_covered_pixel_is_half_transparent_and_premultiplied() {
        let red = 0x00_FF_00_00;
        let mut black = [0x00_00_00; SUBPIXELS];
        let mut white = [0xFF_FF_FF; SUBPIXELS];
        for i in 0..SUBPIXELS / 2 {
            black[i] = red;
            white[i] = red;
        }
        let p = combine(&black, &white, 1, 1)[0];
        assert_eq!(p >> 24, 127, "alpha");
        assert_eq!((p >> 16) & 0xFF, 127, "red, premultiplied by alpha");
    }

    #[test]
    fn unpremultiply_restores_color() {
        assert_eq!(unpremultiply(0), 0);
        assert_eq!(unpremultiply(0x80_40_00_00), 0x80_7F_00_00);
        assert_eq!(unpremultiply(0xFF_12_34_56), 0xFF_12_34_56);
    }
}
