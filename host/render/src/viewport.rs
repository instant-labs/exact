//! The viewport a served page is laid out for (LLP 1048.006).
//!
//! A page whose plan reads `exactViewport()` is rendered at the reader's
//! viewport: the browser's client hints when it sends them
//! (`Sec-CH-Viewport-Width` and `-Height`, the `Sec-CH-Prefers-*` facts),
//! else the class its user agent names — a phone's `pageViewport` and touch
//! screen, a desktop's [`DESKTOP`]. A plan that reads no viewport renders as
//! before, and its pages say nothing of hints.
//!
//! A kept page is kept per **class**: two viewports are one class when
//! every comparison the plan makes on each fact it reads comes out the same
//! for both (`viewport.width <= 700` makes two classes), so the page is the
//! same page. A fact read any other way (a width in arithmetic, a record
//! passed whole) is keyed by its value (`exact_runner::viewport_reads`).

use exact_runner::viewport_reads::Reads as PlanReads;
use exact_runner::Viewport;

/// The layout viewport of a desktop browser that sends no width: a 1280-wide
/// window, the most common desktop width class's lower edge.
pub(crate) const DESKTOP: (f64, f64) = (1280.0, 800.0);

/// The facts a request can say, with the client hint for each (none: the
/// browser has no hint for it; the device class says `pointer`, `hover`, `anyPointer` and `anyHover`).
const HINTED: [(&str, Option<&str>); 10] = [
    ("width", Some("Sec-CH-Viewport-Width")),
    ("height", Some("Sec-CH-Viewport-Height")),
    (
        "prefersReducedMotion",
        Some("Sec-CH-Prefers-Reduced-Motion"),
    ),
    (
        "prefersReducedTransparency",
        Some("Sec-CH-Prefers-Reduced-Transparency"),
    ),
    ("prefersContrast", None),
    ("prefersColorScheme", Some("Sec-CH-Prefers-Color-Scheme")),
    ("pointer", None),
    ("hover", None),
    ("anyPointer", None),
    ("anyHover", None),
];

/// Facts whose fallback depends on device class (`Sec-CH-UA-Mobile` and `User-Agent`).
const DEVICE_FIELDS: [&str; 6] = [
    "width",
    "height",
    "pointer",
    "hover",
    "anyPointer",
    "anyHover",
];

/// Warn when `render=cached` routes exist in a plan that reads device-class
/// `exactViewport()` fields emitting `Vary: User-Agent`, which fragments CDN
/// caches. Returns one human-readable warning per affected `render=cached`
/// route, or empty when no conflict exists.
pub fn check_cache_vary(plan: &exact_plan::Plan) -> Vec<String> {
    let cached: Vec<_> = plan
        .routes
        .iter()
        .filter(|r| !r.notfound && r.render == exact_plan::RenderPolicy::Cached)
        .collect();
    if cached.is_empty() {
        return Vec::new();
    }
    let reads = PlanReads::of_code(plan);
    let fields: Vec<&str> = DEVICE_FIELDS
        .iter()
        .copied()
        .filter(|fact| reads.reads(fact))
        .collect();
    if fields.is_empty() {
        return Vec::new();
    }
    let list = fields.join(", ");
    cached
        .into_iter()
        .map(|route| {
            let name = plan.str(route.name);
            let pattern = plan.str(route.pattern);
            format!(
                "route `{name}` ({pattern}) is render=cached, but the plan reads exactViewport() field(s) {list} which emit `Vary: User-Agent` and fragment CDN caches; prefer CSS `@media` queries or declare render=request"
            )
        })
        .collect()
}

/// What of the viewport a plan reads ([`PlanReads`]), as a server renders,
/// keeps and answers for it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Reads {
    plan: PlanReads,
}

impl Reads {
    pub(crate) fn of(plan: &exact_plan::Plan) -> Reads {
        Reads {
            plan: PlanReads::of(plan),
        }
    }

    pub(crate) fn of_code(plan: &exact_plan::Plan) -> Reads {
        Reads {
            plan: PlanReads::of_code(plan),
        }
    }

    /// Whether the plan reads a fact a request can say (one of [`HINTED`]):
    /// only then is a page rendered at the request's viewport.
    pub(crate) fn any(&self) -> bool {
        HINTED.iter().any(|(fact, _)| self.plan.reads(fact))
    }

    /// Whether it reads what the device class decides: the size of a
    /// browser that sends no hint for it, and the pointing capabilities.
    fn device(&self) -> bool {
        DEVICE_FIELDS.iter().any(|fact| self.plan.reads(fact))
    }

    /// The header lines a page adds: `Accept-CH` naming the hints for the
    /// facts it reads, and `Vary` naming what its viewport was chosen by.
    /// Empty for a plan that reads none.
    pub(crate) fn headers(&self) -> String {
        let hints: Vec<&str> = HINTED
            .iter()
            .filter(|(fact, _)| self.plan.reads(fact))
            .filter_map(|(_, hint)| *hint)
            .collect();
        let mut vary = hints.clone();
        if self.plan.reads("width") {
            vary.push("Viewport-Width");
        }
        if self.device() {
            vary.extend(["Sec-CH-UA-Mobile", "User-Agent"]);
        }
        let mut out = String::new();
        if !hints.is_empty() {
            out.push_str(&format!("Accept-CH: {}\r\n", hints.join(", ")));
        }
        if !vary.is_empty() {
            out.push_str(&format!("Vary: {}\r\n", vary.join(", ")));
        }
        out
    }

    /// The viewport a request with `hints` is rendered at: `page` (the
    /// manifest's `pageViewport`) for a plan that reads none.
    pub(crate) fn viewport(&self, hints: &Hints, page: Viewport) -> Viewport {
        if self.any() {
            hints.viewport(page)
        } else {
            page
        }
    }

    /// The class a kept page of a request with `hints` is kept under beside
    /// its target: empty for a plan that reads no viewport.
    pub(crate) fn class(&self, hints: &Hints, page: Viewport) -> String {
        self.key(&self.viewport(hints, page))
    }

    fn key(&self, viewport: &Viewport) -> String {
        self.plan.key(viewport)
    }
}

/// What a request says of its reader's viewport: its client hints, and
/// whether its user agent is a phone's.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Hints {
    width: Option<f64>,
    height: Option<f64>,
    /// A phone (`Sec-CH-UA-Mobile: ?1`, or a user agent that names one), a
    /// desktop (`?0`, or a browser's user agent that names none), or `None`
    /// when neither tells (a client that is not a browser).
    mobile: Option<bool>,
    dark: Option<bool>,
    reduced_motion: Option<bool>,
    reduced_transparency: Option<bool>,
}

impl Hints {
    /// Read from a request's header lines (`name`, `value`).
    pub(crate) fn parse(headers: &[(&str, &str)]) -> Hints {
        let get = |name: &str| {
            headers
                .iter()
                .find(|(n, _)| n.trim().eq_ignore_ascii_case(name))
                .map(|(_, v)| v.trim().trim_matches('"'))
        };
        // A layout viewport a browser could have, in CSS pixels.
        let size = |v: &str| {
            v.parse::<f64>()
                .ok()
                .filter(|n| (100.0..=10_000.0).contains(n))
        };
        // A phone by either sign wins: an emulated phone in a desktop
        // browser may still say `?0`. A desktop needs one sign of its own.
        let ua = get("user-agent").filter(|ua| ua.starts_with("Mozilla/"));
        let phone_ua = ua.map(|ua| {
            ["Mobi", "Android", "iPhone", "iPod"]
                .iter()
                .any(|word| ua.contains(word))
        });
        let mobile = match (get("sec-ch-ua-mobile"), phone_ua) {
            (Some("?1"), _) | (_, Some(true)) => Some(true),
            (Some("?0"), _) | (_, Some(false)) => Some(false),
            _ => None,
        };
        Hints {
            width: get("sec-ch-viewport-width")
                .or_else(|| get("viewport-width"))
                .and_then(size),
            height: get("sec-ch-viewport-height").and_then(size),
            mobile,
            dark: get("sec-ch-prefers-color-scheme").map(|v| v == "dark"),
            reduced_motion: get("sec-ch-prefers-reduced-motion").map(|v| v == "reduce"),
            reduced_transparency: get("sec-ch-prefers-reduced-transparency").map(|v| v == "reduce"),
        }
    }

    /// The viewport to render at: the hints, else the class the user agent
    /// names — `page` (the manifest's `pageViewport`) for a phone or a
    /// client that says nothing, [`DESKTOP`] for a desktop browser. A
    /// phone's primary input is its touch screen, `pointer: coarse` and
    /// `hover: none` (Media Queries 4 §7), as its runtime reads them; any
    /// other client's is `page`'s.
    pub(crate) fn viewport(&self, page: Viewport) -> Viewport {
        let desktop = self.mobile == Some(false);
        let (width, height) = if desktop {
            DESKTOP
        } else {
            (page.width, page.height)
        };
        let mut viewport = Viewport {
            width: self.width.unwrap_or(width),
            height: self.height.unwrap_or(height),
            preferences: page.preferences,
            fold: page.fold,
            ..page
        };
        let p = &mut viewport.preferences;
        p.dark = self.dark.unwrap_or(p.dark);
        p.reduced_motion = self.reduced_motion.unwrap_or(p.reduced_motion);
        p.reduced_transparency = self.reduced_transparency.unwrap_or(p.reduced_transparency);
        if self.mobile == Some(true) {
            p.pointer = exact_runner::Pointer::Coarse;
            p.hover = exact_runner::Hover::None;
        }
        viewport
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reads(src: &str) -> Reads {
        Reads::of(&contract::compile(src).unwrap())
    }

    const GRID: &str = "shape Viewport\n  width: number\ncomponent A\n  resource viewport = exactViewport() as shape Viewport\n  derive narrow = viewport.width <= 700\n  view\n    column flex-direction=(narrow ? \"column\" : \"row\")\n      text \"a\"\n";

    #[test]
    fn child_props_preserve_viewport_media_activation_and_cache_classes() {
        struct Nothing;
        impl exact_runner::DataSource for Nothing {
            fn query(
                &mut self,
                name: &str,
                _: &[exact_plan::Value],
            ) -> Result<exact_plan::Value, exact_runner::DataError> {
                Err(exact_runner::DataError::UnknownSource(name.into()))
            }
        }
        let source = |child: bool| {
            let body = if child {
                "    Child(width=viewport.width)\ncomponent Child\n  props\n    width: number\n  view\n    text (width >= 640 ? \"wide\" : \"narrow\")\n"
            } else {
                "    text (viewport.width >= 640 ? \"wide\" : \"narrow\")\n"
            };
            format!("shape Viewport\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n{body}")
        };
        let child = source(true);
        let sources = [
            source(false),
            child.clone(),
            child.replace("width >= 640", "640 <= width"),
            child.replace(
                "  view\n    text (width >= 640",
                "  derive wide = width >= 640\n  view\n    text (wide",
            ),
            child.replace(
                "  view\n    text (width >= 640",
                "  derive passed = width\n  view\n    text (passed >= 640",
            ),
        ];
        let plans = sources.map(|source| contract::compile(&source).unwrap());
        for plan in &plans[1..] {
            assert!(plan.derives.iter().any(|r| r.unsettled));
        }
        let observations = plans.each_ref().map(|plan| {
            let reads = exact_runner::viewport_reads::Reads::of(plan);
            let media = reads.media();
            let keys =
                [639.0, 640.0, 800.0, 900.0].map(|width| reads.key(&Viewport::sized(width, 900.0)));
            let rendered = [639.0, 640.0, 800.0, 900.0].map(|width| {
                let page = crate::render_with_at(
                    plan,
                    &|| Nothing,
                    Viewport::sized(width, 900.0),
                    "/",
                    &exact_web::document::Site {
                        name: "",
                        origin: None,
                        base: "/",
                    },
                    crate::DEADLINE,
                    crate::Ids::Any,
                    crate::Projection::Kernel,
                    0.0,
                    &Default::default(),
                )
                .unwrap();
                (page.activate, page.wake, page.document.root)
            });
            eprintln!(
                "media={media:?}, keys={keys:?}, activation={:?}",
                rendered.each_ref().map(|page| page.0)
            );
            (media, keys, rendered)
        });
        for observed in &observations[1..] {
            assert_eq!(&observations[0], observed);
        }
        let (media, keys, rendered) = &observations[0];
        assert_eq!(media.as_ref().unwrap()[0].query, "(width >= 640px)");
        assert_ne!(keys[0], keys[1]);
        assert_eq!(keys[1], keys[2]);
        assert_eq!(keys[2], keys[3]);
        for (activate, _, _) in rendered {
            assert_eq!(*activate, exact_plan::ActivatePolicy::Interaction);
        }
        assert!(rendered[0].2.contains(">narrow<"));
        assert!(rendered[1].2.contains(">wide<"));
    }

    #[test]
    fn shared_viewport_operands_retain_unrestricted_uses() {
        for expression in [
            "width",
            "width / 2",
            "`${width >= 640} ${width}`",
            "(flag ? width : 0) >= 640",
            "width >= (flag ? 640 : 900)",
        ] {
            let source = |child| {
                let body = if child {
                    format!("    Child(width=viewport.width, flag=flag)\ncomponent Child\n  props\n    width: number\n    flag: bool\n  view\n    text `${{{expression}}}`\n")
                } else {
                    format!(
                        "    text `${{{}}}`\n",
                        expression.replace("width", "viewport.width")
                    )
                };
                format!("shape Viewport\n  width: number\ncomponent App\n  state flag = true\n  resource viewport = exactViewport() as shape Viewport\n  view\n{body}")
            };
            let reads = [false, true].map(|child| {
                let plan = contract::compile(&source(child)).unwrap();
                exact_runner::viewport_reads::Reads::of(&plan)
            });
            assert_eq!(reads[0], reads[1], "{expression}");
            assert!(reads[1].media().is_none(), "{expression}");
            assert_ne!(
                reads[1].key(&Viewport::sized(800.0, 900.0)),
                reads[1].key(&Viewport::sized(900.0, 900.0)),
                "{expression}"
            );
        }
    }

    #[test]
    fn a_width_compared_with_constants_is_one_class_per_side() {
        let r = reads(GRID);
        assert!(r.any());
        let at = |w| r.key(&Viewport::sized(w, 900.0));
        assert_eq!(at(390.0), at(700.0));
        assert_eq!(at(1280.0), at(701.0));
        assert_ne!(at(700.0), at(701.0));
        assert_eq!(
            r.headers(),
            "Accept-CH: Sec-CH-Viewport-Width\r\nVary: Sec-CH-Viewport-Width, Viewport-Width, Sec-CH-UA-Mobile, User-Agent\r\n"
        );
        // Constant first reads the same.
        let flipped = reads(&GRID.replace("viewport.width <= 700", "700 >= viewport.width"));
        assert_eq!(flipped.key(&Viewport::sized(700.0, 1.0)), at(700.0));
        assert_ne!(flipped.key(&Viewport::sized(701.0, 1.0)), at(700.0));
    }

    #[test]
    fn a_width_used_otherwise_is_keyed_by_its_value_and_no_read_is_no_key() {
        let r = reads(&GRID.replace("viewport.width <= 700", "viewport.width / 2 <= 350"));
        assert_ne!(
            r.key(&Viewport::sized(390.0, 1.0)),
            r.key(&Viewport::sized(391.0, 1.0))
        );
        let none = reads("component A\n  view\n    text \"a\"\n");
        assert!(!none.any());
        assert_eq!(none.headers(), "");
        assert_eq!(none.key(&Viewport::sized(390.0, 1.0)), "");
    }

    #[test]
    fn hints_else_the_user_agent_choose_the_viewport() {
        let page = Viewport::default();
        let at = |headers: &[(&str, &str)]| Hints::parse(headers).viewport(page);
        let hinted = at(&[
            ("Sec-CH-Viewport-Width", "1440"),
            ("Sec-CH-Viewport-Height", "900"),
            ("Sec-CH-Prefers-Color-Scheme", "\"dark\""),
        ]);
        assert_eq!((hinted.width, hinted.height), (1440.0, 900.0));
        assert!(hinted.preferences.dark);
        // Legacy Viewport-Width is accepted when Sec-CH-Viewport-Width is absent.
        assert_eq!(at(&[("Viewport-Width", "640")]).width, 640.0);
        assert_eq!(
            at(&[("Sec-CH-Viewport-Width", "1440"), ("Viewport-Width", "640")]).width,
            1440.0
        );
        let desktop = at(&[("Sec-CH-UA-Mobile", "?0")]);
        assert_eq!((desktop.width, desktop.height), DESKTOP);
        let safari = at(&[(
            "User-Agent",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15",
        )]);
        assert_eq!(safari.width, DESKTOP.0);
        let phone = at(&[(
            "User-Agent",
            "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148",
        )]);
        assert_eq!((phone.width, phone.height), (page.width, page.height));
        // An emulated phone that still says `?0` is a phone.
        let emulated = at(&[
            ("Sec-CH-UA-Mobile", "?0"),
            (
                "User-Agent",
                "Mozilla/5.0 (Linux; Android 11; moto g power (2022)) Mobile Safari/537.36",
            ),
        ]);
        assert_eq!(emulated.width, page.width);
        // A client that says nothing, or nonsense, gets the page viewport.
        assert_eq!(at(&[("Sec-CH-Viewport-Width", "abc")]), page);
        assert_eq!(at(&[]), page);
        // A phone's primary input is a touch screen; any other client's is the page viewport's.
        let input = |v: Viewport| (v.preferences.pointer, v.preferences.hover);
        let touch = (exact_runner::Pointer::Coarse, exact_runner::Hover::None);
        assert_eq!(input(phone), touch);
        assert_eq!(input(emulated), touch);
        assert_eq!(input(at(&[("Sec-CH-UA-Mobile", "?1")])), touch);
        for other in [desktop, safari, hinted] {
            assert_eq!(input(other), input(page));
        }
    }

    #[test]
    fn a_pointer_read_varies_by_the_device_and_a_preference_read_does_not() {
        let page = Viewport::default();
        let phone = Hints::parse(&[("Sec-CH-UA-Mobile", "?1")]);
        let desktop = Hints::parse(&[("Sec-CH-UA-Mobile", "?0")]);
        let none = Hints::parse(&[]);
        for fact in ["pointer == \"coarse\"", "hover == \"none\""] {
            let name = fact.split(' ').next().unwrap();
            let r = reads(&format!("shape Viewport\n  {name}: string\ncomponent A\n  resource viewport = exactViewport() as shape Viewport\n  derive touch = viewport.{fact}\n  view\n    text (touch ? \"touch\" : \"mouse\")\n"));
            assert!(r.any(), "{fact}");
            // No client hint carries either fact: the device class does.
            assert_eq!(r.headers(), "Vary: Sec-CH-UA-Mobile, User-Agent\r\n");
            assert_ne!(r.class(&phone, page), r.class(&desktop, page), "{fact}");
            assert_eq!(r.class(&none, page), r.class(&desktop, page), "{fact}");
        }
        // A plan that reads neither the size nor the input keeps one page for every device.
        let scheme = reads("shape Viewport\n  prefersColorScheme: string\ncomponent A\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text viewport.prefersColorScheme\n");
        assert_eq!(
            scheme.headers(),
            "Accept-CH: Sec-CH-Prefers-Color-Scheme\r\nVary: Sec-CH-Prefers-Color-Scheme\r\n"
        );
        assert_eq!(scheme.class(&phone, page), scheme.class(&desktop, page));
        // Reading only height does not vary by legacy Viewport-Width.
        let height = reads("shape Viewport\n  height: number\ncomponent A\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text (viewport.height > 700 ? \"tall\" : \"short\")\n");
        assert_eq!(
            height.headers(),
            "Accept-CH: Sec-CH-Viewport-Height\r\nVary: Sec-CH-Viewport-Height, Sec-CH-UA-Mobile, User-Agent\r\n"
        );
    }

    #[test]
    fn explicit_and_inferred_interaction_routes_emit_fullscreen_wake_and_select_capture_only_when_needed(
    ) {
        struct Nothing;
        impl exact_runner::DataSource for Nothing {
            fn query(
                &mut self,
                name: &str,
                _: &[exact_plan::Value],
            ) -> Result<exact_plan::Value, exact_runner::DataError> {
                Err(exact_runner::DataError::UnknownSource(name.into()))
            }
        }
        let site = exact_web::document::Site {
            name: "",
            origin: None,
            base: "/",
        };
        let js_shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>FS</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{margin:0}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
        let wasm_shell = include_str!("../../web/index.html");
        for (explicit, route) in [
            (false, "routes nav\n  home \"/\" render=build\n"),
            (
                true,
                "routes nav\n  home \"/\" render=build activate=interaction\n",
            ),
        ] {
            let src = format!("{route}shape Viewport\n  fullscreen: bool\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text (viewport.fullscreen ? \"full\" : \"window\")\n");
            let plan = contract::compile(&src).unwrap();
            for ids in [crate::Ids::Any, crate::Ids::Runtime] {
                let rendered = crate::render_with_at(
                    &plan,
                    &|| Nothing,
                    Viewport::default(),
                    "/",
                    &site,
                    crate::DEADLINE,
                    ids,
                    crate::Projection::Kernel,
                    0.0,
                    &Default::default(),
                )
                .unwrap();
                let waits = ids == crate::Ids::Any || explicit;
                assert_eq!(
                    rendered.activate,
                    if waits {
                        exact_plan::ActivatePolicy::Interaction
                    } else {
                        exact_plan::ActivatePolicy::Inferred
                    },
                    "{route} {ids:?}"
                );
                assert_eq!(
                    rendered.wake,
                    if waits {
                        r#"[["fullscreen",false]]"#
                    } else {
                        ""
                    },
                    "{route} {ids:?}"
                );
                if waits {
                    let js_html = crate::page(js_shell, &rendered).unwrap();
                    assert!(
                        js_html.contains("data-wake=\"[[&quot;fullscreen&quot;,false]]\""),
                        "{js_html}"
                    );
                    assert!(js_html.contains(crate::page::capture_js_for(true)));
                    let wasm_html = crate::page(wasm_shell, &rendered).unwrap();
                    assert!(
                        wasm_html.contains("data-wake=\"[[&quot;fullscreen&quot;,false]]\""),
                        "{wasm_html}"
                    );
                    assert!(wasm_html.contains("src=\"./document-glue.js\""));
                }
            }
        }
        // A plan without `fullscreen` emits plain `capture_js()` with no fullscreen wake code,
        // and the server CSP admits the fullscreen capture variant by SHA-256 hash.
        let plain = contract::compile(
            "routes nav\n  home \"/\" render=build activate=interaction\ncomponent App\n  view\n    text \"plain\"\n",
        )
        .unwrap();
        let plain_rendered = crate::render_with_at(
            &plain,
            &|| Nothing,
            Viewport::default(),
            "/",
            &site,
            crate::DEADLINE,
            crate::Ids::Any,
            crate::Projection::Kernel,
            0.0,
            &Default::default(),
        )
        .unwrap();
        let plain_html = crate::page(js_shell, &plain_rendered).unwrap();
        assert!(plain_html.contains(&format!("<script>{}</script>", crate::capture_js())));
        assert!(!plain_html.contains("fullscreenchange"));

        // Explicit `activate=interaction` displaying whole `width` beside `fullscreen` still
        // emits the fullscreen wake on both JS and wasm shells; an inferred route does not wait.
        let width_and_full = contract::compile(
            "routes nav\n  home \"/\" render=build\n  explicit \"/explicit\" render=build activate=interaction\nshape Viewport\n  width: number\n  fullscreen: bool\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text `${viewport.width}:${viewport.fullscreen ? \"full\" : \"window\"}`\n",
        )
        .unwrap();
        let inferred_wf = crate::render_with_at(
            &width_and_full,
            &|| Nothing,
            Viewport::default(),
            "/",
            &site,
            crate::DEADLINE,
            crate::Ids::Any,
            crate::Projection::Kernel,
            0.0,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(inferred_wf.activate, exact_plan::ActivatePolicy::Inferred);
        assert_eq!(inferred_wf.wake, "");
        let explicit_wf = crate::render_with_at(
            &width_and_full,
            &|| Nothing,
            Viewport::default(),
            "/explicit",
            &site,
            crate::DEADLINE,
            crate::Ids::Runtime,
            crate::Projection::Kernel,
            0.0,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(
            explicit_wf.activate,
            exact_plan::ActivatePolicy::Interaction
        );
        assert_eq!(explicit_wf.wake, r#"[["fullscreen",false]]"#);
        let wf_js = crate::page(js_shell, &explicit_wf).unwrap();
        assert!(wf_js.contains("data-wake=\"[[&quot;fullscreen&quot;,false]]\""));
        assert!(wf_js.contains(crate::page::capture_js_for(true)));
        let wf_wasm = crate::page(wasm_shell, &explicit_wf).unwrap();
        assert!(wf_wasm.contains("data-wake=\"[[&quot;fullscreen&quot;,false]]\""));

        // A wasm `activate=interaction` page reading only `width >= 700` emits no `data-wake`,
        // and one reading `width >= 700` beside `fullscreen` emits only the fullscreen entry on wasm.
        let width_only = contract::compile(
            "routes nav\n  home \"/\" render=build activate=interaction\nshape Viewport\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text (viewport.width >= 700 ? \"wide\" : \"narrow\")\n",
        )
        .unwrap();
        let width_rendered = crate::render_with_at(
            &width_only,
            &|| Nothing,
            Viewport::default(),
            "/",
            &site,
            crate::DEADLINE,
            crate::Ids::Runtime,
            crate::Projection::Kernel,
            0.0,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(width_rendered.wake, "");
        let width_wasm = crate::page(wasm_shell, &width_rendered).unwrap();
        assert!(!width_wasm.contains("data-wake"), "{width_wasm}");

        let cmp_and_full = contract::compile(
            "routes nav\n  home \"/\" render=build\nshape Viewport\n  width: number\n  fullscreen: bool\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text (viewport.width >= 700 ? (viewport.fullscreen ? \"wf\" : \"w\") : \"n\")\n",
        )
        .unwrap();
        let cmp_rendered = crate::render_with_at(
            &cmp_and_full,
            &|| Nothing,
            Viewport::default(),
            "/",
            &site,
            crate::DEADLINE,
            crate::Ids::Any,
            crate::Projection::Kernel,
            0.0,
            &Default::default(),
        )
        .unwrap();
        assert!(cmp_rendered.wake.contains("(width >= 700px)"));
        assert!(cmp_rendered.wake.contains("\"fullscreen\""));
        let cmp_wasm = crate::page(wasm_shell, &cmp_rendered).unwrap();
        assert!(cmp_wasm.contains("data-wake=\"[[&quot;fullscreen&quot;,false]]\""));
        assert!(!cmp_wasm.contains("700px"), "{cmp_wasm}");
    }

    #[test]
    fn any_pointer_and_any_hover_vary_by_device_and_contrast_adds_no_headers() {
        let page = Viewport::default();
        let phone = Hints::parse(&[("Sec-CH-UA-Mobile", "?1")]);
        let desktop = Hints::parse(&[("Sec-CH-UA-Mobile", "?0")]);
        let none = Hints::parse(&[]);

        let phone_vp = phone.viewport(page);
        let desktop_vp = desktop.viewport(page);
        assert_eq!(
            phone_vp.field("anyPointer"),
            Some(exact_plan::Value::list(vec![exact_plan::Value::str(
                "coarse"
            )]))
        );
        assert_eq!(
            phone_vp.field("anyHover"),
            Some(exact_plan::Value::str("none"))
        );
        assert_eq!(
            desktop_vp.field("anyPointer"),
            Some(exact_plan::Value::list(vec![exact_plan::Value::str(
                "fine"
            )]))
        );
        assert_eq!(
            desktop_vp.field("anyHover"),
            Some(exact_plan::Value::str("hover"))
        );

        let any_pointer_plan = contract::compile(
            "shape Viewport\n  anyPointer: string[]\ncomponent A\n  resource viewport = exactViewport() as shape Viewport\n  derive touch = viewport.anyPointer.includes(\"coarse\")\n  view\n    text (touch ? \"touch\" : \"mouse\")\n",
        )
        .unwrap();
        let any_pointer_reads = Reads::of(&any_pointer_plan);
        assert!(any_pointer_reads.any());
        assert_eq!(
            any_pointer_reads.headers(),
            "Vary: Sec-CH-UA-Mobile, User-Agent\r\n"
        );
        assert_ne!(
            any_pointer_reads.class(&phone, page),
            any_pointer_reads.class(&desktop, page)
        );
        assert_eq!(
            any_pointer_reads.class(&none, page),
            any_pointer_reads.class(&desktop, page)
        );
        assert!(
            exact_runner::viewport_reads::Reads::of(&any_pointer_plan)
                .media()
                .is_none(),
            "reading anyPointer whole has no wake media query"
        );

        let any_hover_plan = contract::compile(
            "shape Viewport\n  anyHover: string\ncomponent A\n  resource viewport = exactViewport() as shape Viewport\n  derive noHover = viewport.anyHover == \"none\"\n  view\n    text (noHover ? \"touch\" : \"mouse\")\n",
        )
        .unwrap();
        let any_hover_reads = Reads::of(&any_hover_plan);
        assert!(any_hover_reads.any());
        assert_eq!(
            any_hover_reads.headers(),
            "Vary: Sec-CH-UA-Mobile, User-Agent\r\n"
        );
        assert_ne!(
            any_hover_reads.class(&phone, page),
            any_hover_reads.class(&desktop, page)
        );
        assert_eq!(
            any_hover_reads.class(&none, page),
            any_hover_reads.class(&desktop, page)
        );
        assert_eq!(
            exact_runner::viewport_reads::Reads::of(&any_hover_plan)
                .media()
                .unwrap()[0]
                .query,
            "not all and (any-hover: hover)"
        );

        let contrast = reads(
            "shape Viewport\n  prefersContrast: string\ncomponent A\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text viewport.prefersContrast\n",
        );
        assert!(contrast.headers().is_empty(), "{:?}", contrast.headers());
    }

    #[test]
    fn check_cache_vary_warns_only_for_cached_routes_reading_device_fields() {
        let cached_width = contract::compile(
            "routes nav\n  home \"/\" render=cached\n  detail \"/d\" render=request\nshape Viewport\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text (viewport.width >= 640 ? \"wide\" : \"narrow\")\n",
        )
        .unwrap();
        let warnings = check_cache_vary(&cached_width);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("`home`"), "{warnings:?}");
        assert!(warnings[0].contains("width"), "{warnings:?}");
        assert!(warnings[0].contains("Vary: User-Agent"), "{warnings:?}");

        // CSS `@media` alone does not trigger `Vary: User-Agent` in JS builds.
        let cached_css_media = contract::compile(
            "routes nav\n  home \"/\" render=cached\ncomponent App\n  view\n    box padding=8\n      @media (width >= 900px)\n        padding=24\n      text \"ok\"\n",
        )
        .unwrap();
        assert!(check_cache_vary(&cached_css_media).is_empty());

        // Reading only `prefersColorScheme` emits no `Vary: User-Agent`.
        let cached_scheme = contract::compile(
            "routes nav\n  home \"/\" render=cached\nshape Viewport\n  prefersColorScheme: string\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text viewport.prefersColorScheme\n",
        )
        .unwrap();
        assert!(check_cache_vary(&cached_scheme).is_empty());

        // Non-cached routes reading `width` emit no cache-fragmentation warning.
        let request_width = contract::compile(
            "routes nav\n  home \"/\" render=request\nshape Viewport\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text `${viewport.width}`\n",
        )
        .unwrap();
        assert!(check_cache_vary(&request_width).is_empty());
    }
}
