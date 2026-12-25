//! Inter (SIL Open Font License, see common/fonts/LICENSE.txt), carried inside the programs that call this: their text
//! looks the same on every PC, with nothing installed. A font chosen in WinRust Settings or in Windows still wins.

use windows_sys::Win32::Graphics::Gdi::AddFontMemResourceEx;

const INTER: [&[u8]; 3] = [
    include_bytes!("../../fonts/Inter-Regular.ttf"),
    include_bytes!("../../fonts/Inter-Medium.ttf"),
    include_bytes!("../../fonts/Inter-SemiBold.ttf"),
];

/// Loads Inter for this process only and makes it the sans face (`style::sans_face`). Call before the first paint, and
/// draw with [`super::draw_text`]: GDI alone knows the heavier cuts only as families of their own.
///
/// # Safety
/// Calls into GDI; no preconditions beyond being called from a normal thread.
pub unsafe fn load_inter() {
    let mut loaded = 0;
    for data in INTER {
        super::add_font(data); // what draws the text
        // for the few places that draw or measure with GDI alone
        let count = 0u32; // how many fonts Windows made of it
        let font = unsafe { AddFontMemResourceEx(data.as_ptr().cast(), data.len() as u32, std::ptr::null(), &count) };
        if !font.is_null() {
            loaded += 1;
        }
    }
    if loaded == INTER.len() {
        crate::style::use_embedded_sans("Inter");
    }
}
