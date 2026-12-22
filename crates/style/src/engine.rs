//! The engine's front door: the built-in stylesheet (compiled in by the app, with the tokens of the current look in front) and a build that never fails.
use crate::cascade::Interaction;
use crate::doc::Doc;
use crate::layout::Scene;
use crate::sheet::Sheet;
use crate::text::Measure;
use crate::virt::Builders;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

pub struct Engine {
    sheet: Rc<Sheet>,
}

impl Engine {
    pub fn new(css: &str) -> Self {
        Self {
            sheet: Rc::new(Sheet::parse(css)),
        }
    }

    /// Build a scene. Never fails: if the stylesheet makes the layout panic, the bare tree is laid out without it.
    pub fn build(
        &self,
        doc: &Doc,
        viewport: (f32, f32),
        it: Interaction,
        builders: &Builders,
        measure: &mut Measure,
    ) -> Scene {
        for sheet in [self.sheet.clone(), Rc::new(Sheet::default())] {
            let d = doc.clone();
            if let Ok(Ok(s)) = catch_unwind(AssertUnwindSafe(|| {
                Scene::build(d, sheet, viewport, it, None, builders, measure)
            })) {
                return s;
            }
        }
        // The bare sheet cannot fail on a valid tree; reaching this means the tree itself is broken.
        Scene::build(
            Doc::default(),
            Rc::new(Sheet::default()),
            viewport,
            it,
            None,
            &Builders::new(),
            measure,
        )
        .unwrap_or_else(|_| unreachable!("an empty document always builds"))
    }
}
