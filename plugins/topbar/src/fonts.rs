//! Inter, carried in the exe (`common/fonts/`, loaded by `winrust_common::dwrite::load_inter`), and the sizes the bar
//! sets it in.
/// Logical sizes of the bar's labels, its small text, and the clock and keyboard layout. Inter's letters are taller and
/// wider than Segoe UI's at the same size: its small text and clock are set a step smaller.
pub(crate) fn bar_text_px(face: &str) -> [i32; 3] {
    if face == "Inter" { [13, 11, 12] } else { [13, 12, 13] }
}
