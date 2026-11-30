//! Owned GDI resources.
//!
//! Each type frees its handle in `Drop`, so no return path can leak a handle or free it twice,
//! and every constructor checks the Win32 result before handing out a value.

use std::marker::PhantomData;
use std::ptr::NonNull;

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GET_STOCK_OBJECT_FLAGS, GetStockObject, HDC, HGDIOBJ, RGBQUAD,
    SelectObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

/// A memory device context, deleted on drop.
pub struct MemDc(HDC);

impl MemDc {
    pub fn new() -> Option<Self> {
        // SAFETY: a null DC asks for a memory DC compatible with the screen; no other
        // preconditions. The result is checked below.
        let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        (!dc.is_null()).then_some(Self(dc))
    }

    pub const fn handle(&self) -> HDC {
        self.0
    }

    /// Keeps `obj` selected until the guard is dropped. `obj` cannot be deleted meanwhile.
    pub fn select<'a>(&'a self, obj: &'a GdiObject) -> Selected<'a> {
        Selected::new(self, obj.0)
    }

    /// Selects a stock object (null pen, null brush…), which never needs deleting.
    pub fn select_stock(&self, stock: GET_STOCK_OBJECT_FLAGS) -> Selected<'_> {
        // SAFETY: stock objects are owned by the system and valid for the whole process.
        let obj = unsafe { GetStockObject(stock) };
        Selected::new(self, obj)
    }
}

impl Drop for MemDc {
    fn drop(&mut self) {
        // SAFETY: we created this DC and own it; `Drop` runs exactly once. Every `Selected`
        // guard borrows `self`, so all selections were already undone.
        unsafe { DeleteDC(self.0) };
    }
}

/// A selection of a GDI object into a DC; the previous object is restored on drop.
pub struct Selected<'a> {
    dc: HDC,
    old: HGDIOBJ,
    _borrow: PhantomData<&'a ()>,
}

impl<'a> Selected<'a> {
    fn new(dc: &'a MemDc, obj: HGDIOBJ) -> Self {
        // SAFETY: `dc` is a live DC (borrowed for 'a) and `obj` is a live GDI object that
        // outlives the guard (borrowed for 'a, or a stock object).
        let old = unsafe { SelectObject(dc.0, obj) };
        Self {
            dc: dc.0,
            old,
            _borrow: PhantomData,
        }
    }
}

impl Drop for Selected<'_> {
    fn drop(&mut self) {
        // SAFETY: `dc` is still alive (borrowed for the guard's lifetime) and `old` is the
        // object it held before, which GDI kept alive while it was deselected.
        unsafe { SelectObject(self.dc, self.old) };
    }
}

/// A GDI object (pen, brush, font, bitmap), deleted on drop.
pub struct GdiObject(HGDIOBJ);

impl GdiObject {
    /// Takes ownership of a freshly created object; `None` if creation failed.
    pub fn new(handle: HGDIOBJ) -> Option<Self> {
        (!handle.is_null()).then_some(Self(handle))
    }

    pub const fn handle(&self) -> HGDIOBJ {
        self.0
    }
}

impl Drop for GdiObject {
    fn drop(&mut self) {
        // SAFETY: we own the object; any selection of it borrowed `self` and has ended.
        unsafe { DeleteObject(self.0) };
    }
}

/// A 32-bit, top-down DIB section with direct access to its pixels (BGRA, one `u32` each).
pub struct Dib {
    bitmap: GdiObject,
    bits: NonNull<u32>,
    len: usize,
}

impl Dib {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let len = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?;
        if len == 0 {
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
                biWidth: width,
                biHeight: -height, // negative: top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [RGBQUAD::default()],
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: `bmi` describes a valid 32-bpp bitmap; `bits` receives the pixel pointer.
        // A null DC is allowed with DIB_RGB_COLORS. Both results are checked below.
        let handle = unsafe {
            CreateDIBSection(
                std::ptr::null_mut(),
                &raw const bmi,
                DIB_RGB_COLORS,
                &raw mut bits,
                std::ptr::null_mut(),
                0,
            )
        };
        let bitmap = GdiObject::new(handle)?;
        let bits = NonNull::new(bits.cast::<u32>())?;
        Some(Self { bitmap, bits, len })
    }

    pub const fn bitmap(&self) -> &GdiObject {
        &self.bitmap
    }

    /// The pixels. Call `GdiFlush` first if GDI drew into the bitmap.
    pub const fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: CreateDIBSection returned a buffer of `len` 32-bit pixels that stays valid
        // as long as `self.bitmap` lives. `&mut self` rules out any other Rust reference, and
        // GDI only writes into it while drawing, which callers finish before calling this.
        unsafe { std::slice::from_raw_parts_mut(self.bits.as_ptr(), self.len) }
    }
}

/// An icon, destroyed on drop.
pub struct Icon(HICON);

impl Icon {
    pub fn new(handle: HICON) -> Option<Self> {
        (!handle.is_null()).then_some(Self(handle))
    }

    pub const fn handle(&self) -> HICON {
        self.0
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: we created the icon and own it; the shell copies icons it displays, so
        // destroying ours does not affect a tray icon already set.
        unsafe { DestroyIcon(self.0) };
    }
}
