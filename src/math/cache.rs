//! The shared cache of compiled formulas and their errors.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use gpui_kit::*;

/// A compiled expression, ready to be drawn as one image.
#[derive(Clone)]
pub struct RenderedMath {
    pub image: Arc<Image>,
    /// Natural SVG size in logical pixels.
    pub width: f32,
    pub height: f32,
}

/// A successful SVG or the Typst error for one expression.
///
/// Errors are cached too, so a broken formula is not recompiled on every edit.
pub type MathResult = Result<Arc<RenderedMath>, String>;

/// Compiled expressions, keyed by mode and source.
#[derive(Clone, Default)]
pub struct MathCache(Arc<Mutex<std::collections::HashMap<String, MathResult>>>);

impl MathCache {
    /// A clone of the cached result, if the source has been compiled.
    pub fn get(&self, key: &str) -> Option<MathResult> {
        self.0.lock().ok()?.get(key).cloned()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.0
            .lock()
            .map(|cache| cache.contains_key(key))
            .unwrap_or(false)
    }

    pub fn insert(&self, key: String, value: MathResult) {
        if let Ok(mut cache) = self.0.lock() {
            cache.insert(key, value);
        }
    }

    /// Drop entries the document no longer refers to.
    pub fn retain(&self, live: &HashSet<String>) {
        if let Ok(mut cache) = self.0.lock() {
            cache.retain(|key, _| live.contains(key));
        }
    }
}
