//! Bound style-derived `data-exact-*` mark bindings and static presence-row partitioning.

use super::super::Em;
use crate::style;
use exact_kernel::{NodeType, StyleId};
use exact_plan::{BindingKind, BindingsRow, NodesRow};
use exact_web::host::template::Parts;
use std::fmt::Write as _;

impl Em<'_> {
    /// Emit `P(e, "data-exact-...", ...)` mark bindings beside a bound style row so
    /// base sheets and runtime modules read attributes rather than `[style*=]` selectors.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_style_marks(
        &mut self,
        i: u32,
        row: &NodesRow,
        kind: NodeType,
        id: StyleId,
        b: &BindingsRow,
        e: &str,
        f: &str,
        parts: &Parts,
        shift: bool,
        scope: &crate::code::Scope,
    ) -> Result<(), String> {
        let plan = self.plan;
        let button = kind == NodeType::Control && parts.props.contains_key("data-button-style");
        let image = kind == NodeType::Image;
        let select = parts.tag == "select";
        // The rows that size an image beside its width and height (host/web `element_symbol.rs`).
        let sizes = |b: &BindingsRow| {
            use StyleId::{
                AlignSelf, AspectRatio, Bottom, BoxSizing, FlexBasis, FlexGrow, Left, Right, Top,
            };
            let sizing = matches!(
                StyleId::from_bit(b.id as u32),
                Some(
                    AspectRatio
                        | BoxSizing
                        | Top
                        | Right
                        | Bottom
                        | Left
                        | FlexGrow
                        | FlexBasis
                        | AlignSelf
                )
            );
            b.kind == BindingKind::Style && b.written && sizing
        };
        let hit_slop = |b: &BindingsRow| {
            b.kind == BindingKind::Style
                && matches!(
                    StyleId::from_bit(b.id as u32),
                    Some(
                        StyleId::HitSlopTop
                            | StyleId::HitSlopRight
                            | StyleId::HitSlopBottom
                            | StyleId::HitSlopLeft
                    )
                )
        };
        let is_press_row = |b: &BindingsRow| {
            b.kind == BindingKind::Style
                && match StyleId::from_bit(b.id as u32) {
                    Some(
                        StyleId::PressScale
                        | StyleId::PressTranslate
                        | StyleId::PressOpacity
                        | StyleId::PressOpacityTo
                        | StyleId::PressBackgroundColor
                        | StyleId::PressColor,
                    ) => true,
                    Some(StyleId::Translate) => shift,
                    _ => false,
                }
        };
        let mark = match id {
            StyleId::BorderWidthTop if b.written => Some("data-exact-top-width"),
            StyleId::BorderStyleTop if b.written => Some("data-exact-top-style"),
            StyleId::BorderWidthBottom if b.written => Some("data-exact-bottom-width"),
            StyleId::BorderStyleBottom if b.written => Some("data-exact-bottom-style"),
            StyleId::BackgroundImage if b.written => Some("data-exact-background-image"),
            StyleId::Display if parts.tag != "option" => Some("data-exact-hidden"),
            StyleId::PositionType => Some("data-exact-fixed"),
            StyleId::Animation => Some("data-exact-anim-state"),
            StyleId::DragTimeline => Some("data-exact-drag-timeline"),
            StyleId::ScrollTimelineName => Some("data-exact-scroll-timeline"),
            StyleId::ViewTimelineName => Some("data-exact-view-timeline"),
            StyleId::LayoutTransition => Some("data-exact-layout-transition"),
            StyleId::ExitAnimation => Some("data-exact-exit-animation"),
            StyleId::Fit => Some("data-exact-fit"),
            StyleId::SymbolEffect => Some("data-exact-symbol-effect"),
            StyleId::Width if b.written && (button || image) => Some("data-exact-width"),
            StyleId::Height if b.written && (button || image || select) => {
                Some("data-exact-height")
            }
            StyleId::MaxHeight if b.written && button => Some("data-exact-max-height"),
            StyleId::PaddingTop if b.written && button => Some("data-exact-padding-top"),
            StyleId::PaddingRight if b.written && button => Some("data-exact-padding-right"),
            StyleId::PaddingBottom if b.written && button => Some("data-exact-padding-bottom"),
            StyleId::PaddingLeft if b.written && button => Some("data-exact-padding-left"),
            // A literal sizing row holds a value always, and its mark is the template's.
            _ if sizes(b) && image && !parts.props.contains_key("data-symbol-sized") => {
                Some("data-symbol-sized")
            }
            _ if hit_slop(b) && !parts.props.contains_key("data-exact-hit-slop") => {
                Some("data-exact-hit-slop")
            }
            _ if is_press_row(b) => Some("data-exact-press"),
            _ => None,
        };
        if id == StyleId::AnimationTimeline {
            self.nodes
                .bind(i, b.id, "data-exact-timeline", !self.drag_timelines);
            self.nodes.bind(i, b.id, "data-exact-clock", false);
            let p = self.uses.rt("P");
            let named = if !self.drag_timelines {
                "\"css\""
            } else {
                "/^\\s*(?:scroll|view)\\(/i.test(v)?\"css\":\"name\""
            };
            let _ = write!(
                self.out,
                "{p}({e},\"data-exact-timeline\",()=>{{const v=({f})();if(v==null||/^\\s*(unset|auto|(-exact-)?clock\\([\\s\\S]*\\))?\\s*$/i.test(v))return null;if(/^\\s*none\\s*$/i.test(v))return\"none\";return {named}}});"
            );
            let _ = write!(
                self.out,
                "{p}({e},\"data-exact-clock\",()=>{{const v=({f})();return v!=null&&/^\\s*-exact-clock\\(\\s*([^)\\s]+)\\s*\\)\\s*$/i.test(v)?\"\":null}});"
            );
        }
        let Some(name) = mark else {
            return Ok(());
        };
        self.nodes.bind(i, b.id, name, false);
        let p = self.uses.rt("P");
        if name == "data-symbol-sized" {
            // An image's sizing rows share this mark, which is there while any of them holds a value: the
            // first one's binding asks them all, and the others write nothing.
            let rows: Vec<_> = (row.bindings.iter().map(|b| plan.binding(b)))
                .filter(|b| sizes(b) && style::literal(plan, plan.code(b.expr)).is_none())
                .collect();
            if rows.first().is_some_and(|first| first.id == b.id) {
                let mut unheld = Vec::new();
                for other in &rows {
                    let f = if other.id == b.id {
                        f.to_string()
                    } else {
                        self.bound(i, e, other, scope)?
                    };
                    unheld.push(format!("({f})()==null"));
                }
                let unheld = unheld.join("&&");
                let _ = write!(self.out, "{p}({e},\"{name}\",()=>{unheld}?null:\"\");");
            }
        } else if name == "data-exact-hit-slop" {
            let rows: Vec<_> = (row.bindings.iter().map(|b| plan.binding(b)))
                .filter(|b| hit_slop(b) && style::binding_literal(plan, b).is_none())
                .collect();
            if rows.first().is_some_and(|first| first.id == b.id) {
                let mut unheld = Vec::new();
                for other in &rows {
                    let g = if other.id == b.id {
                        f.to_string()
                    } else {
                        self.bound(i, e, other, scope)?
                    };
                    unheld.push(format!(
                        "(v=>v==null||typeof v===\"string\"&&/^\\s*(?:unset)?\\s*$/i.test(v))(({g})())"
                    ));
                }
                let unheld = unheld.join("&&");
                let _ = write!(self.out, "{p}({e},\"{name}\",()=>{unheld}?null:\"\");");
            }
        } else if name == "data-exact-press" {
            let rows: Vec<_> = (row.bindings.iter().map(|b| plan.binding(b)))
                .filter(|b| is_press_row(b) && style::binding_literal(plan, b).is_none())
                .collect();
            if rows.first().is_some_and(|first| first.id == b.id) {
                let mut checks = Vec::new();
                for (press_id, token, css_prefix) in [
                    (StyleId::PressScale, "scale", "--exact-press:"),
                    (
                        StyleId::PressTranslate,
                        "translate",
                        "--exact-press-translate:",
                    ),
                    (
                        StyleId::Translate,
                        "base-translate",
                        "--exact-base-translated:",
                    ),
                    (StyleId::PressOpacity, "opacity", "--exact-press-opacity:"),
                    (
                        StyleId::PressOpacityTo,
                        "opacity-to",
                        "--exact-press-opacity-to:",
                    ),
                    (
                        StyleId::PressBackgroundColor,
                        "bg",
                        "--exact-press-background-color:",
                    ),
                    (StyleId::PressColor, "color", "--exact-press-color:"),
                ] {
                    if let Some(other) = rows.iter().find(|r| r.id == press_id as u16) {
                        let g = if other.id == b.id {
                            f.to_string()
                        } else {
                            self.bound(i, e, other, scope)?
                        };
                        let cond = match press_id {
                            StyleId::PressScale => format!(
                                "(v=>!(v==null||!String(v).trim()||/^\\s*(?:unset|initial|inherit|revert|revert-layer)\\s*$/i.test(String(v))||(Number.isFinite(Number(v))?Number(v)===1:!/^\\s*(?:var|calc)\\(/i.test(String(v)))))(({g})())"
                            ),
                            StyleId::PressTranslate => {
                                let pp = self.uses.rt("pressTranslateParts");
                                format!("Boolean({pp}(({g})()))")
                            }
                            StyleId::Translate => {
                                let tp = self.uses.rt("translateParts");
                                format!("Boolean({tp}(({g})()))")
                            }
                            StyleId::PressOpacity | StyleId::PressOpacityTo => format!(
                                "(v=>{{if(v==null)return false;const t=String(v).trim();if(!t||/^(?:unset|initial|inherit|revert|revert-layer)$/i.test(t))return false;return Number.isFinite(Number(t))||/^(?:[+-]?(?:\\d+\\.?\\d*|\\.\\d+)%|(?:var|calc)\\()/i.test(t)}})(({g})())"
                            ),
                            _ => format!(
                                "(v=>{{if(v==null)return false;const t=String(v).trim();return Boolean(t)&&!/^(?:unset|initial|inherit|revert|revert-layer)$/i.test(t)}})(({g})())"
                            ),
                        };
                        checks.push(format!("if({cond})t.push(\"{token}\");"));
                    } else if parts.css.contains(css_prefix) {
                        checks.push(format!("t.push(\"{token}\");"));
                    }
                }
                let body = checks.join("");
                let _ = write!(
                    self.out,
                    "{p}({e},\"{name}\",()=>{{const t=[];{body}return t.length?t.join(\" \"):null}});"
                );
            }
        } else if name == "data-exact-anim-state" {
            let _ = write!(
                self.out,
                "{p}({e},\"{name}\",()=>{{const s=({})(({f})());return s==null?null:s.includes(\"running\")?\"running\":\"paused\"}});",
                style::AUTHORED_PLAY_STATE
            );
        } else if name == "data-exact-layout-transition" {
            let parser = crate::paint::Parser::Transition.emit(plan, &mut self.uses);
            let _ = write!(
                self.out,
                "{p}({e},\"{name}\",()=>{{const v=({f})();return v!=null&&Boolean(({parser})(v,false)?.layout)?\"\":null}});"
            );
        } else {
            let when = if id == StyleId::Display {
                if parts.css.split(';').any(|d| d.trim() == "display:none") {
                    "v==null||/^\\s*none\\s*$/i.test(v)?\"\":null"
                } else {
                    "/^\\s*none\\s*$/i.test(v)?\"\":null"
                }
            } else if id == StyleId::PositionType {
                if parts.css.split(';').any(|d| d.trim() == "position:fixed") {
                    "v==null||/^\\s*fixed\\s*$/i.test(v)?\"\":null"
                } else {
                    "/^\\s*fixed\\s*$/i.test(v)?\"\":null"
                }
            } else if matches!(
                id,
                StyleId::DragTimeline
                    | StyleId::ScrollTimelineName
                    | StyleId::ViewTimelineName
                    | StyleId::ExitAnimation
            ) {
                "v==null||/^\\s*(?:none|unset)?\\s*$/i.test(String(v))?null:\"\""
            } else if id == StyleId::Fit {
                "v===\"shrink\"?\"\":null"
            } else if id == StyleId::SymbolEffect {
                "/^(bounce|pulse|scale)$/.test(v)?\"\":null"
            } else {
                "v==null?null:\"\""
            };
            let _ = write!(
                self.out,
                "{p}({e},\"{name}\",()=>{{const v=({f})();return {when}}});"
            );
        }
        Ok(())
    }
}

/// The `@keyframes` that animate `scale`: a pressed node plays their
/// `-exact-press` copies.
pub(crate) fn press_keyframes(plan: &exact_plan::Plan) -> Vec<String> {
    plan.keyframes
        .iter()
        .filter(|k| {
            exact_motion::Keyframes::parse(plan.str(k.css))
                .is_ok_and(|f| f.css().contains("scale:") || f.css().contains("translate:"))
        })
        .map(|k| plan.str(k.name).to_string())
        .collect()
}

/// Scan the presence and runtime-read custom property declarations (LLP 1063)
/// in a node's static CSS, returned in the order they were written.
/// Only `PRESENCE_ROWS` are lifted out of `*css`; all other `--exact-*`
/// declarations stay in the node's static class (isolated via `@property { inherits: false }`).
pub(crate) fn presence_decls(css: &mut String, media: &[(String, String)]) -> String {
    let keep_press_timing = media
        .iter()
        .any(|(_, d)| d.contains("--exact-press-timing:"));
    let mut kept = String::new();
    let mut taken = String::new();
    for decl in css.split_inclusive(';') {
        let is_presence_row = super::super::motion::PRESENCE_ROWS
            .iter()
            .any(|p| decl.starts_with(p));
        let is_runtime_row = is_presence_row
            || (!(keep_press_timing && decl.starts_with("--exact-press-timing:"))
                && [
                    "--exact-drag-timeline:",
                    "--exact-animation-timeline:",
                    "--exact-animation-play-state:",
                    "--exact-animation-clock:",
                    "--exact-animation-range:",
                    "--exact-timeline-scope:",
                    "--exact-scroll-timeline:",
                    "--exact-css-timeline:",
                    "--exact-view-timeline:",
                    "--exact-press:",
                    "--exact-press-haptic:",
                    "--exact-press-translate:",
                    "--exact-press-x:",
                    "--exact-press-y:",
                    "--exact-base-translated:",
                    "--exact-press-timing:",
                    "--exact-press-timing-in:",
                    "--exact-press-opacity:",
                    "--exact-press-opacity-to:",
                    "--exact-press-background-color:",
                    "--exact-press-color:",
                    "--exact-fit:",
                    "--exact-symbol-effect:",
                    "--exact-hit-slop-",
                ]
                .iter()
                .any(|p| decl.starts_with(p)));
        if is_runtime_row {
            taken.push_str(decl);
        }
        if !is_presence_row {
            kept.push_str(decl);
        }
    }
    *css = kept;
    taken
}
