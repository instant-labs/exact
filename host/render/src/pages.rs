//! Enumeration (LLP 1048.000 D2): a parameterized route's pages, from the
//! source its `pages=` names — asked once, in a render's environment, each
//! value of the route's one parameter made a location by the route table.
//! The build renders them; the server lists them in its sitemap.
use crate::{Anonymous, Executor};
use exact_plan::{Plan, RoutesRow, Value};
use exact_runner::{
    Answer, DataSource, Dispatch, FailureKind, Outcome, RequestOut, RunnerError, Store,
};
use std::time::{Duration, Instant};

/// A route's listed pages: the locations that are its own, and each value
/// that is no page of the route, with why it is refused.
#[derive(Debug, Default, PartialEq)]
pub struct Listed {
    /// The route's own pages.
    pub locations: Vec<String>,
    /// `(location, why)`: a value the route's pattern can't hold has no
    /// location, and one whose location the router gives another route is
    /// that route's page (LLP 1048.000 D2).
    pub refused: Vec<(Option<String>, String)>,
}

/// The pages route `row` lists, or none when it names no source; `Err` when
/// its source fails or its answer is no list of strings. The source answers
/// as a render of `page` does: the page the host draws at `/`, whose base a
/// relative fetch resolves against and whose origin's requests are the
/// host's own (`page_url::render_ctx`).
pub fn pages<D: DataSource>(
    plan: &Plan,
    data: D,
    row: &RoutesRow,
    deadline: Duration,
    page: std::sync::Arc<exact_runner::RenderWeb>,
) -> Result<Listed, String> {
    let source = plan.str(row.pages);
    if source.is_empty() {
        return Ok(Listed::default());
    }
    let route = plan.str(row.name);
    let fail = |why: String| format!("route `{route}`'s pages ({source}): {why}");
    // The identity gate (LLP 1023 D5), as at boot and `make_realm`: another
    // app's source is never wrapped, bound, preloaded, activated or asked.
    if !plan.is_app(data.app_id()) {
        return Err(fail(format!(
            "{:?}",
            RunnerError::app_mismatch(&plan.app_id, data.app_id())
        )));
    }
    let args = match Value::from_bytes(plan.bytes(row.pages_args)) {
        Ok(Value::List(args)) => args.to_vec(),
        _ => return Err(fail("its arguments don't decode".into())),
    };
    let mut data = Anonymous::new(data);
    data.render_web(Some(page.clone()));
    // The deadline waits for the source, not for the transport to start.
    let mut executor = Executor::start(data.grants());
    executor.set_render_page(page.page_origin.as_deref(), crate::page_url::draw());
    let until = Instant::now() + deadline;
    data.bind(plan);
    loop {
        match data.preload() {
            Ok(true) => break,
            Ok(false) if Instant::now() < until => std::thread::sleep(Duration::from_millis(1)),
            Ok(false) => return Err(fail("the data module didn't prepare in time".into())),
            Err(e) => return Err(fail(format!("{e:?}"))),
        }
    }
    data.activate().map_err(|e| fail(format!("{e:?}")))?;
    let mut store = Store::new(data.grants(), Vec::new());
    let mut answer = data
        .answer(&mut store, source, &args)
        .map_err(|e| fail(format!("{e:?}")))?;
    let mut ticket = 0;
    let value = loop {
        let request = match answer {
            Answer::Now(value) => break value,
            Answer::Later(request) => request,
        };
        // Every turn meets the deadline: a source re-asked without end gets
        // its outcome at once, every time.
        if Instant::now() >= until {
            return Err(fail("it didn't answer before the deadline".into()));
        }
        ticket += 1;
        let out = RequestOut {
            completion: None,
            class: exact_runner::RequestClass::Ordered,
            ticket,
            target: format!("{route} pages"),
            request,
            forced: false,
        };
        // A deadline out of range, or a keepalive Fetch would not send, is refused at admission on every host, and
        // its refusal is the source's to shape (LLP 1016 D4).
        let ruled = out
            .request
            .timeout_refusal()
            .or(out.request.keepalive_refusal())
            .is_some();
        // A long poll on work that is no HTTP request (LLP 1016.000 D8): refused before its work runs.
        let dispatch = match out.request.continuation {
            _ if ruled || out.request.long_poll_refusal().is_some() => Dispatch::Missing,
            Some(token) => data.dispatch(token, &store),
            None => Dispatch::Missing,
        };
        let admitted = match dispatch {
            Dispatch::Run(work) => executor.run(out, Some(work)),
            Dispatch::Held => Err("its work was held".into()),
            // A source asks its answer again: it settles with no work.
            Dispatch::Again => executor.again(&out),
            Dispatch::Host(_) | Dispatch::Missing => executor.run(out, None),
        };
        let outcome = match admitted {
            Err(message) if ruled => {
                // The refusal of an ordered request fences the next until it settles, which it does here.
                let behind = executor.resume_ordered();
                assert!(
                    behind.is_empty(),
                    "the enumerator asks one request at a time"
                );
                Outcome::Failed {
                    kind: FailureKind::Refused,
                    message,
                }
            }
            Err(why) => return Err(fail(why)),
            Ok(()) => {
                debug_assert!(!ruled, "admission refuses a request its rule refuses");
                loop {
                    executor.begin_pump();
                    if let Some((_, outcome, _)) = executor.drain().pop() {
                        break outcome;
                    }
                    if Instant::now() >= until {
                        return Err(fail("it didn't answer before the deadline".into()));
                    }
                    executor.wait(until);
                }
            }
        };
        answer = data
            .parse(&mut store, source, &args, outcome)
            .map_err(|e| fail(format!("{e:?}")))?;
    };
    let Value::List(values) = value else {
        return Err(fail("its answer isn't a list".into()));
    };
    let values = values
        .iter()
        .map(|value| value.as_str())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| fail("its answer isn't a list of strings".into()))?;
    let mut listed = Listed::default();
    for value in values {
        let location = match exact_web::document::route_location(plan, route, value) {
            Ok(location) => location,
            Err(why) => {
                let value = serde_json::to_string(value).unwrap();
                listed.refused.push((None, fail(format!("the value {value} can't be a path segment: {why}. Leave the value out of the list"))));
                continue;
            }
        };
        // The router gives the location to the first declared pattern that matches it, and the route's own matches it,
        // so the route that answers is this one or one declared before it
        let other = exact_web::document::route_at(plan, &location).map_or("", |r| plan.str(r.name));
        if other == route {
            listed.locations.push(location);
        } else {
            let value = serde_json::to_string(value).unwrap();
            let why = fail(format!("the value {value} is at {location}, which route `{other}`, declared before `{route}`, answers, so the page there is `{other}`'s, not `{route}`'s. Leave the value out of the list, or give one of the two routes another path"));
            listed.refused.push((Some(location), why));
        }
    }
    Ok(listed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_runner::DataError;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct Guarded {
        app: &'static str,
        touched: Arc<AtomicUsize>,
    }

    impl DataSource for Guarded {
        fn app_id(&self) -> &str {
            self.app
        }
        fn grants(&self) -> &str {
            self.touched.fetch_add(1, Ordering::SeqCst);
            ""
        }
        fn render_web(&mut self, _: Option<Arc<exact_runner::RenderWeb>>) {
            self.touched.fetch_add(1, Ordering::SeqCst);
        }
        fn bind(&mut self, _: &Plan) {
            self.touched.fetch_add(1, Ordering::SeqCst);
        }
        fn preload(&self) -> Result<bool, DataError> {
            self.touched.fetch_add(1, Ordering::SeqCst);
            Ok(true)
        }
        fn activate(&mut self) -> Result<(), DataError> {
            self.touched.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            self.touched.fetch_add(1, Ordering::SeqCst);
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            self.touched.fetch_add(1, Ordering::SeqCst);
            Ok(Answer::Now(Value::list(vec![Value::str("1")])))
        }
    }

    #[test]
    fn pages_refuses_another_apps_source_before_binding_or_loading() {
        let mut plan = contract::compile(
            "routes nav\n  tab home \"/\" render=build\n    post \"/post/:post\" render=build pages=posts(\"public\")\ncomponent A\n  view\n    text \"a\"\n",
        )
        .unwrap();
        plan.app_id = "com.example.blog".into();
        let row = plan
            .routes
            .iter()
            .find(|r| plan.str(r.name) == "post")
            .unwrap();

        let touched = Arc::new(AtomicUsize::new(0));
        let err = pages(
            &plan,
            Guarded {
                app: "com.example.shop",
                touched: touched.clone(),
            },
            row,
            Duration::from_secs(5),
            crate::page_url::render_ctx(None, "/", None),
        )
        .unwrap_err();
        assert!(err.contains("AppMismatch"), "{err}");
        assert!(err.contains("com.example.blog"), "{err}");
        assert!(err.contains("com.example.shop"), "{err}");
        assert_eq!(touched.load(Ordering::SeqCst), 0);

        let listed = pages(
            &plan,
            Guarded {
                app: "com.example.blog",
                touched: touched.clone(),
            },
            row,
            Duration::from_secs(5),
            crate::page_url::render_ctx(None, "/", None),
        )
        .unwrap();
        assert_eq!(listed.locations, ["/post/1"]);
        assert!(touched.load(Ordering::SeqCst) > 0);
    }
}
