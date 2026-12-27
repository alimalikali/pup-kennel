//! The fonts of the laptop.

use slint::fontique_012::{fontique::GenericFamily, shared_collection};

/// The name of the font that the desktop uses for code.
pub fn monospace() -> Option<String> {
    let mut fonts = shared_collection();
    let family = fonts.generic_families(GenericFamily::Monospace).next()?;
    fonts.family_name(family).map(str::to_owned)
}
