use std::{cell::RefCell, collections::HashMap};
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{Result, w},
};
#[derive(PartialEq, Eq, Hash, Clone, Copy)]
pub enum Align {
    Left,
    Middle,
    Right,
}

pub(super) struct Fonts {
    factory: IDWriteFactory,
    cache: RefCell<HashMap<(u8, bool, Align), IDWriteTextFormat>>,
}
impl Fonts {
    pub fn new() -> Result<Self> {
        // SAFETY: DirectWrite returns an owned factory reference.
        Ok(Self {
            factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)? },
            cache: RefCell::default(),
        })
    }
    pub fn format(&self, size: u8, bold: bool, align: Align) -> Result<IDWriteTextFormat> {
        let key = (size, bold, align);
        if let Some(fmt) = self.cache.borrow().get(&key) {
            return Ok(fmt.clone());
        }
        // SAFETY: font and locale are static wide strings. Cached formats are immutable after setup.
        unsafe {
            let weight = if size == 23 {
                DWRITE_FONT_WEIGHT_BOLD
            } else if bold {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            };
            let fmt = self.factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size as f32,
                w!("ru-RU"),
            )?;
            fmt.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            self.cache.borrow_mut().insert(key, fmt.clone());
            Ok(fmt)
        }
    }
}
