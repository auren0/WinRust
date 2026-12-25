//! Fonts a program carries inside itself, with nothing installed and no file next to it. DirectWrite does not see GDI's
//! private fonts, so they get a collection of their own.

use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::sync::Mutex;

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory5, IDWriteFontCollection, IDWriteInMemoryFontFileLoader,
};
use windows::core::{BOOL, Interface, PCWSTR};

static FONTS: Mutex<Vec<&'static [u8]>> = Mutex::new(Vec::new());

/// Adds a font file's bytes. Call before the first text is drawn.
pub fn add_font(data: &'static [u8]) {
    FONTS.lock().unwrap_or_else(|e| e.into_inner()).push(data);
}

struct Built {
    collection: IDWriteFontCollection,
    _loader: IDWriteInMemoryFontFileLoader, // must live as long as the collection made through it
}

// per thread, like the engine, and like it never dropped: see engine::Kept
thread_local! {
    static BUILT: RefCell<Option<ManuallyDrop<Option<Built>>>> = const { RefCell::new(None) };
}

fn build() -> Option<Built> {
    let fonts = FONTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if fonts.is_empty() {
        return None;
    }
    unsafe {
        let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let loader = factory.CreateInMemoryFontFileLoader().ok()?;
        factory.RegisterFontFileLoader(&loader).ok()?;
        let set = factory.CreateFontSetBuilder().ok()?;
        for data in fonts {
            let file = loader.CreateInMemoryFontFileReference(&factory, data.as_ptr().cast(), data.len() as u32, None).ok()?;
            set.AddFontFile(&file).ok()?;
        }
        let collection = factory.CreateFontCollectionFromFontSet(&set.CreateFontSet().ok()?).ok()?;
        Some(Built { collection: collection.cast().ok()?, _loader: loader })
    }
}

/// The collection that holds `face`, when it is one of the carried fonts; None: it is the system's.
pub(super) fn collection_for(face: &[u16]) -> Option<IDWriteFontCollection> {
    BUILT.with_borrow_mut(|slot| {
        let built = slot.get_or_insert_with(|| ManuallyDrop::new(build())).as_ref()?;
        let (mut index, mut exists) = (0u32, BOOL(0));
        unsafe { built.collection.FindFamilyName(PCWSTR(face.as_ptr()), &mut index, &mut exists) }.ok()?;
        exists.as_bool().then(|| built.collection.clone())
    })
}
