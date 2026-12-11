use super::*;

#[cfg(test)]
mod tests {
    use exact_plan::Value;
    use exact_runner::{DataError, DataSource, Runner};
    use exact_web::document::{project_for_js_with, project_tree, Writing};

    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
    }

    /// EXACT: a route that lists its links (`links=`) carries the values in
    /// its row of the route table, after its external policy and fallback,
    /// written in the route or as the body of a `fn` with no parameters, an
    /// empty list included; a route with no list keeps the row it had
    /// (router.js `routes`, `follows`).
    #[test]
    fn a_route_that_lists_its_links_carries_them_in_its_row() {
        let emit = |source: &str| {
            super::emit(&contract::compile(source).unwrap(), false, false)
                .unwrap()
                .js
        };
        let app = "\ncomponent Root\n  view\n    text \"a\"\n";
        let written = emit(&format!(
            "routes nav\n  home \"/\"\n  item \"/items/:id\" links=[\"ai\", \"com\"]\n  doc \"/docs/:page\"\n{app}"
        ));
        assert!(
            written.contains(
                "([[\"home\",\"/\",-1,0,0],[\"item\",\"/items/:id\",-1,0,0,0,-1,[\"ai\",\"com\"]],[\"doc\",\"/docs/:page\",-1,0,0]])"
            ),
            "{written}"
        );
        let named = emit(&format!(
            "fn ids(): string[] = [\"ai\", \"com\"]\n\nroutes nav\n  home \"/\"\n  item \"/items/:id\" links=ids()\n{app}"
        ));
        assert!(
            named.contains("[\"item\",\"/items/:id\",-1,0,0,0,-1,[\"ai\",\"com\"]]"),
            "{named}"
        );
        let none = emit(&format!(
            "routes nav\n  home \"/\"\n  item \"/items/:id\" links=[]\n{app}"
        ));
        assert!(
            none.contains("[\"item\",\"/items/:id\",-1,0,0,0,-1,[]]"),
            "{none}"
        );
    }

    /// EXACT: `links=` lists one parameter's values as strings the compiler
    /// reads as written: a route with no parameter or with two, a list that
    /// holds another value, a `fn` whose body is no written list and a call
    /// of anything else are each refused.
    #[test]
    fn a_routes_links_are_one_parameters_written_strings() {
        let refused = |routes: &str| {
            contract::compile(&format!(
                "fn ids(): string[] = [\"ai\"].filter(v => v != \"\")\n\nroutes nav\n  home \"/\"\n{routes}\ncomponent Root\n  view\n    text \"a\"\n"
            ))
            .unwrap_err()
            .to_string()
        };
        let one = "`links=` lists the values of one parameter";
        let error = refused("  about \"/about\" links=[\"ai\"]\n");
        assert!(
            error.contains(one) && error.contains("route `about` has 0"),
            "{error}"
        );
        let error = refused("  pair \"/items/:id/:part\" links=[\"ai\"]\n");
        assert!(
            error.contains(one) && error.contains("route `pair` has 2"),
            "{error}"
        );
        let written = "`links=` is a list of strings the compiler reads as written";
        for value in ["[\"ai\", 1]", "ids()", "missing()", "\"ai\""] {
            let error = refused(&format!("  item \"/items/:id\" links={value}\n"));
            assert!(
                error.contains(written) && error.contains("route `item`"),
                "{value}: {error}"
            );
        }
    }
    /// A page's `rem` and `em` lengths and text styles are written without a
    /// kernel as a kernel writes them: each `em` against the font size the
    /// kernel resolves around it (`em` font sizes nested in a `rem` one, a
    /// symbol's box drawn at the font size it inherits, an `em` under a text
    /// style). Where the fold holds no font size, a native control's, or for
    /// a viewport length, it refuses.
    #[test]
    fn a_document_writes_rem_and_em_as_a_kernel_resolves_them() {
        exact_web::link(exact_web_capabilities::ALL);
        let documents = |source: &str| {
            let plan = contract::compile(source).unwrap();
            let mut runner = Runner::boot(
                plan,
                NoData,
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let kernel = project_for_js_with(&runner, "/", None).unwrap().root;
            let direct = runner.document_tree().map(|tree| {
                project_tree(&tree, &runner, Writing::at("/"))
                    .unwrap()
                    .0
                    .root
            });
            (kernel, direct.map_err(|e| e.to_string()))
        };
        let page = concat!(
            "component App\n  view\n",
            "    column testId=\"outer\" font-size=\"1.25rem\" padding=\"0.5em\"\n",
            "      column testId=\"inner\" font-size=\"0.75em\" margin-top=\"1.5em\" row-gap=\"2rem\"\n",
            "        text testId=\"deep\" \"deep\" font-size=\"1.5em\" letter-spacing=\"0.1em\" line-height=\"1.25em\"\n",
            "        image \"symbol:star\" testId=\"star\"\n",
            "      text testId=\"title\" \"title\" font-size=\"-exact-title1\" padding-top=\"0.5em\"\n",
        );
        let (kernel, direct) = documents(page);
        // 1.25rem is 20 px and 0.75em of it 15, at which a drawn symbol's
        // box is 18 (`symbol-scale`); unresolved, the box would be 14.4.
        assert!(kernel.contains("width='18'"), "{kernel}");
        assert_eq!(direct.as_deref(), Ok(kernel.as_str()));
        for (refused, why) in [
            (page.replace("\"1.25rem\"", "\"2vw\""), "a viewport length"),
            (
                page.replace(
                    "        image",
                    "        button \"Go\" padding-left=\"0.5em\"\n        image",
                ),
                "a native control's font",
            ),
        ] {
            let (_, direct) = documents(&refused);
            assert!(
                direct.as_ref().is_err_and(|e| e.contains(why)),
                "{direct:?}"
            );
        }
    }
}

#[cfg(test)]
mod head_render_tests {
    use exact_plan::Value;
    use exact_runner::{DataError, DataSource, Runner};
    use exact_web::document::{project_for_js_with, Site};

    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
    }

    /// The head's tags a crawler and a share sheet read, in order: each
    /// description, robots, Open Graph and Twitter tag, and the canonical and
    /// alternate links.
    fn crawled(head: &str) -> Vec<&str> {
        let read = [
            "<meta name=\"description\"",
            "<meta name=\"robots\"",
            "<meta property=\"og:",
            "<meta name=\"twitter:",
            "<link rel=\"canonical\"",
            "<link rel=\"alternate\"",
        ];
        let mut tags = Vec::new();
        let mut rest = head;
        while let Some(at) = rest.find('<') {
            let end = rest[at..].find('>').map_or(rest.len(), |end| at + end + 1);
            let tag = &rest[at..end];
            if read.iter().any(|start| tag.starts_with(start)) {
                tags.push(tag);
            }
            rest = &rest[end..];
        }
        tags
    }

    /// The render host writes each page's head as head-render.json says, which
    /// the JS render is held to as well (head-moves.test.mjs), so the two
    /// renderers write one head: a head's `url` is its og:url, and each of its
    /// `languages` an alternate link; a head with neither writes its
    /// canonical as og:url and no alternates; a page with no head, the app's
    /// name and none of the head's own tags.
    #[test]
    fn the_render_hosts_head_is_the_fixtures() {
        exact_web::link(exact_web_capabilities::ALL);
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../head-render.json")).unwrap();
        let plan = contract::compile(fixture["app"].as_str().unwrap()).unwrap();
        let name = fixture["name"].as_str().unwrap();
        let pages = fixture["pages"].as_object().unwrap();
        assert_eq!(pages.len(), 4);
        for (path, tags) in pages {
            let runner = Runner::boot(
                plan.clone(),
                NoData,
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                path,
            )
            .unwrap();
            let site = Site {
                name,
                ..Default::default()
            };
            let document = project_for_js_with(&runner, path, None).unwrap();
            let head = document.page_head(runner.plan(), &site, path).unwrap();
            let want: Vec<&str> = tags
                .as_array()
                .unwrap()
                .iter()
                .map(|tag| tag.as_str().unwrap())
                .collect();
            assert_eq!(crawled(&head), want, "{path}: {head}");
        }
    }

    /// A literal `languages` names each language once, in any case; a
    /// computed one keeps the first (the fixture's list).
    #[test]
    fn a_literal_languages_names_each_language_once() {
        let error = contract::compile(concat!(
            "component App\n  view\n    column\n",
            "      head languages=\"de https://example.com/de DE https://example.com/at\"\n",
        ))
        .unwrap_err()
        .to_string();
        assert!(error.contains("`languages` names `DE` twice"), "{error}");
        assert!(contract::compile(concat!(
            "component App\n  view\n    column\n",
            "      head languages=\"de https://example.com/de en https://example.com/\"\n",
        ))
        .is_ok());
    }
}
