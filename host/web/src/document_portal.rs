//! Where a served document puts an element that says `portal`, so the
//! JavaScript runtime adopts it where it is shown (@ref LLP 1013.002 D7): a
//! placeholder comment at its declaration, `portal` and its instance key,
//! after the anchors before it there and in a list's item wrapper; its
//! element, marked with the same key (`data-exact-portal`), right after the
//! placeholder when `portal` leaves it there, else after its destination's
//! own children and anchors, or in the hidden, inert holder that follows the
//! root ([`Document::held`](super::Document::held)). That is where
//! `portal.js` keeps it once placed, and its render writes the same
//! (`portal`, `place`). It is built at its declaration, so its tags are
//! the declaration's: a box declared in a button is a `<span>` wherever it
//! is shown. One whose declaration takes presses is marked
//! `data-exact-portal-press`, so the capture script queues a press on it
//! before the runtime starts, and none on another, whose press is its
//! declaration's (`capture.js`). The wasm runtime's form, which carries no
//! anchors, is the kernel's tree alone.

use super::{tag_of, RowProjection, Source, SymbolStyle, Walk};
use crate::document::DocumentError;
use exact_kernel::ViewId;
use exact_plan::EventKind;
use std::borrow::Cow;

impl<S: Source> Walk<'_, '_, S> {
    /// The anchors of the form the JavaScript runtime adopts.
    pub(super) fn adopted(&self) -> Option<&exact_runner::Anchors> {
        self.anchors.as_ref()
    }

    /// `id`'s children in the order its served document holds them: those it
    /// declares, a bearer placed elsewhere among them for its placeholder,
    /// then those `portal` places in it, its own included.
    pub(super) fn placed_children<'c>(
        &self,
        id: ViewId,
        children: &'c [ViewId],
    ) -> (Cow<'c, [ViewId]>, Vec<ViewId>) {
        let Some(anchors) = self.adopted() else {
            return (Cow::Borrowed(children), Vec::new());
        };
        let arriving: Vec<ViewId> = (children.iter().copied())
            .filter(|c| anchors.away(*c))
            .collect();
        let declared = match anchors.declared(id) {
            Some(declared) => {
                debug_assert!(
                    (children.iter()).all(|c| arriving.contains(c) || declared.contains(c)),
                    "view {id}: a child shown here is neither declared here nor placed here"
                );
                Cow::Owned(declared.to_vec())
            }
            None if arriving.is_empty() => Cow::Borrowed(children),
            None => Cow::Owned(
                (children.iter().copied())
                    .filter(|c| !arriving.contains(c))
                    .collect(),
            ),
        };
        (declared, arriving)
    }

    /// A bearer's instance key: its plan site, then the served key of each
    /// row around it (`mount.js` `instanceKey`). `None` for any other
    /// element; `Some(None)` where a row's key has no served form, which the
    /// runtime cannot claim, so it builds the page afresh.
    pub(super) fn portal_key(&self, id: ViewId) -> Option<Option<String>> {
        let keys = self.adopted()?.bearer(id)?;
        let site = (self.site_of)(id).expect("a bearer is a plan node's");
        Some(crate::document_keys::instance_key(site.0, keys))
    }

    /// The elements bearer `id` is declared in, innermost first, which need
    /// not be those it is shown in.
    fn declared_in(&self, id: ViewId) -> impl Iterator<Item = ViewId> + '_ {
        let anchors = self.adopted();
        std::iter::successors(anchors.and_then(|a| a.declared_in(id)), move |&v| {
            anchors.and_then(|a| a.declared_in(v))
        })
    }

    /// Whether bearer `id` is declared in an element that takes presses, as
    /// `portal.js` `pressed` reads its declaration's `data-exact-on`.
    pub(super) fn pressed(&self, id: ViewId) -> bool {
        self.adopted().is_some_and(|a| a.bearer(id).is_some())
            && self
                .declared_in(id)
                .any(|v| (self.handlers.get(&v)).is_some_and(|k| k.contains(&EventKind::Press)))
    }

    /// Bearer `id`, written where `portal` places it, away from its
    /// declaration, with the tags it has there.
    pub(super) fn moved(
        &mut self,
        id: ViewId,
        up: Option<ViewId>,
        symbol_style: SymbolStyle,
        row: Option<RowProjection>,
        in_menu: bool,
    ) -> Result<(), DocumentError> {
        let src = self.src;
        let phrasing = (self.declared_in(id)).any(|v| {
            src.facts(v)
                .is_some_and(|f| crate::host::element::phrasing_only(tag_of(&f, false)))
        });
        let open = std::mem::replace(&mut self.phrasing, u32::from(phrasing));
        let written = self.element(id, up, symbol_style, false, row, in_menu);
        self.phrasing = open;
        written
    }

    /// At `child`'s place among its declaration's children, its placeholder
    /// where it says `portal`; whether `portal` places it elsewhere.
    pub(super) fn placeholder(&mut self, child: ViewId) -> bool {
        let Some(key) = self.portal_key(child) else {
            return false;
        };
        self.out.push_str("<!--portal");
        if let Some(key) = key {
            self.out.push(' ');
            self.out.push_str(&key);
        }
        self.out.push_str("-->");
        self.adopted().is_some_and(|a| a.away(child))
    }

    /// The hidden bearers, alive and shown nowhere (D2), in the holder
    /// `portal.js` keeps them in, which follows `#exact-root` in the body:
    /// written apart from the root and never streamed with it. Empty where
    /// none is hidden.
    pub(super) fn holder(&mut self, symbol_style: SymbolStyle) -> Result<String, DocumentError> {
        let hidden = self
            .adopted()
            .map(|a| a.hidden().to_vec())
            .unwrap_or_default();
        if hidden.is_empty() {
            return Ok(String::new());
        }
        let (start, sink) = (self.out.len(), self.sink.take());
        // Off the page, as a hidden route is: a page scroller in it is not
        // the document's.
        self.hidden += 1;
        self.out.push_str("<div data-exact-portals inert>");
        let written = (hidden.into_iter())
            .try_for_each(|mover| self.moved(mover, None, symbol_style, None, false));
        self.out.push_str("</div>");
        self.hidden -= 1;
        self.sink = sink;
        written?;
        debug_assert!(self.sent <= start, "the holder was streamed with the root");
        Ok(self.out.split_off(start))
    }
}
