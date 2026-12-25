//! Tabular figures: every digit as wide as the others, so a clock does not change its width with the seconds. Segoe UI
//! has them as it is; Inter's are proportional until asked (the `tnum` feature).

use std::cell::Cell;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{D2D1_DRAW_TEXT_OPTIONS, ID2D1DCRenderTarget, ID2D1SolidColorBrush};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_TEXT_RANGE, IDWriteFactory, IDWriteTextFormat,
    IDWriteTextLayout,
};

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}

/// Text drawn and measured on this thread has tabular figures until the guard is dropped.
pub struct TabularGuard(bool);

impl Drop for TabularGuard {
    fn drop(&mut self) {
        ON.set(self.0);
    }
}

pub fn tabular_scope() -> TabularGuard {
    TabularGuard(ON.replace(true))
}

pub(super) fn active() -> bool {
    ON.get()
}

/// Asks the first `len` UTF-16 units of `layout` for tabular figures.
pub(super) fn set(dw: &IDWriteFactory, layout: &IDWriteTextLayout, len: usize) {
    unsafe {
        let Ok(typography) = dw.CreateTypography() else { return };
        let feature = DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 };
        if typography.AddFontFeature(feature).is_ok() {
            let _ = layout.SetTypography(&typography, DWRITE_TEXT_RANGE { startPosition: 0, length: len as u32 });
        }
    }
}

/// `DrawText` with tabular figures. False when no layout could be made: nothing was drawn.
pub(super) fn draw(
    dw: &IDWriteFactory,
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    text: &[u16],
    format: &IDWriteTextFormat,
    rect: &D2D_RECT_F,
    options: D2D1_DRAW_TEXT_OPTIONS,
) -> bool {
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let Ok(layout) = (unsafe { dw.CreateTextLayout(text, format, w, h) }) else { return false };
    set(dw, &layout, text.len());
    unsafe { rt.DrawTextLayout(windows_numerics::Vector2 { X: rect.left, Y: rect.top }, &layout, brush, options) };
    true
}
