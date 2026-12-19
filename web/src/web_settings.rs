//! Stable keys for the root settings explicitly listed by a standalone web publication.
use super::{slot_decoder, Plan};
use crate::resource::quote;
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, num::NonZeroU32};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    #[serde(default)]
    namespace: String,
    version: NonZeroU32,
    pub(super) slots: BTreeMap<String, Slot>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Slot {
    #[serde(default)]
    from: Vec<Legacy>,
    #[serde(default)]
    scope: Scope,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    #[default]
    Origin,
    Window,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Legacy {
    key: String,
    #[serde(default)]
    path: Vec<String>,
}

impl Settings {
    pub(super) fn runtime(
        &self,
        plan: &Plan,
        persisted: &[(usize, u32)],
    ) -> Result<String, String> {
        let private = std::cell::OnceCell::new();
        let mut has_imports = false;
        let mut has_window = false;
        let mut rows = Vec::new();
        for &(index, id) in persisted {
            let slot = &plan.slots[id as usize];
            let name = plan.str(slot.name);
            let decode = slot_decoder(plan, slot.ty)
                .ok_or_else(|| format!("unsupported persisted setting {name}"))?;
            let mut window = "";
            let (key, imports) = match self.slots.get(name) {
                Some(setting) => {
                    if matches!(setting.scope, Scope::Window) {
                        has_window = true;
                        window = ",1";
                    }
                    has_imports |= !setting.from.is_empty();
                    let imports = setting
                        .from
                        .iter()
                        .map(|source| {
                            let path = source
                                .path
                                .iter()
                                .map(|s| quote(s))
                                .collect::<Vec<_>>()
                                .join(",");
                            format!("[{},[{path}]]", quote(&source.key))
                        })
                        .collect::<Vec<_>>()
                        .join(",");
                    (
                        format!("exact:settings:{}:{}:{name}", self.namespace, self.version),
                        imports,
                    )
                }
                None => {
                    let digest = private.get_or_init(|| crate::web_keep::plan_digest12(plan));
                    (format!("exact:persist:v1:{digest}:{name}"), String::new())
                }
            };
            rows.push(format!(
                "[{index},{},{decode},[{imports}]{window}]",
                quote(&key)
            ));
        }
        let runtime =
            crate::routes::select_template(include_str!("web-settings.js"), "legacy", has_imports);
        Ok(format!(
            "const PERSIST_SLOTS=[{}];\n{}",
            rows.join(","),
            crate::routes::select_template(&runtime, "window", has_window)
        ))
    }

    pub(crate) fn read(manifest: &Value, plan: &Plan) -> Result<Option<Self>, String> {
        let Some(raw) = manifest.get("web_settings") else {
            return Ok(None);
        };
        let mut settings: Self =
            serde_json::from_value(raw.clone()).map_err(|why| format!("web_settings: {why}"))?;
        if raw.get("namespace").is_none() {
            settings.namespace = manifest["app"]["id"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
        }
        if settings.namespace.is_empty()
            || !settings
                .namespace
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(
                "web_settings.namespace needs letters, digits, dots, hyphens or underscores".into(),
            );
        }
        if settings.slots.is_empty() {
            return Err("web_settings.slots needs at least one root persisted state".into());
        }
        for (name, slot) in &settings.slots {
            if !plan
                .slots
                .iter()
                .any(|s| s.persist && s.owner.is_none() && plan.str(s.name) == name)
            {
                return Err(format!(
                    "web_settings.slots.{name} must name a root state declared persist"
                ));
            }
            if slot
                .from
                .iter()
                .any(|s| s.key.is_empty() || s.key.starts_with("exact:settings:"))
            {
                return Err(format!("web_settings.slots.{name}.from needs a named legacy key outside the stable settings namespace"));
            }
        }
        Ok(Some(settings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn storage_event_syncs_origin_settings_across_tabs() {
        let compiled = contract::compile(
            r#"component App:
  state order = "default" persist
  state tabOnly = "local" persist
  view:
    text `${order} ${tabOnly}`
"#,
        )
        .unwrap();
        let plan = Plan::new(&compiled);
        let manifest = json!({
            "app": { "id": "com.example.sync" },
            "web_settings": {
                "namespace": "sync",
                "version": 1,
                "slots": {
                    "order": {},
                    "tabOnly": { "scope": "window" }
                }
            }
        });
        let settings = Settings::read(&manifest, &plan).unwrap().unwrap();
        let runtime = settings.runtime(&plan, &[(0, 0), (1, 1)]).unwrap();
        let check = format!(
            r#"
const listeners = [];
globalThis.addEventListener = (type, fn) => {{ if (type === 'storage') listeners.push(fn); }};
const store = new Map();
let sets = 0;
globalThis.localStorage = {{
  getItem: k => store.has(k) ? store.get(k) : null,
  setItem: (k, v) => {{ sets++; store.set(k, v); }},
}};
globalThis.sessionStorage = {{ getItem: () => null, setItem: () => {{}} }};
{runtime}
let s0 = persistHydrate(0, 'default');
let s1 = persistHydrate(1, 'local');
const read = () => [s0, s1];
const edits = [];
const write = (i, v) => edits.push([i, v]);
function turn(body) {{
  edits.length = 0;
  body();
  for (const [i, v] of edits) {{ if (i === 0) s0 = v; else s1 = v; }}
  persistSave();
  return 'Accepted';
}}
const fire = e => listeners.forEach(fn => fn(e));
fire({{ key: 'exact:settings:sync:1:order', newValue: JSON.stringify('custom'), storageArea: globalThis.localStorage }});
if (s0 !== 'custom' || sets !== 0) throw Error('did not sync updated setting: ' + JSON.stringify({{ s0, sets }}));
fire({{ key: 'exact:settings:sync:1:tabOnly', newValue: JSON.stringify('other'), storageArea: globalThis.localStorage }});
if (s1 !== 'local') throw Error('window-scoped setting should ignore storage events');
fire({{ key: 'exact:settings:sync:1:order', newValue: null, storageArea: globalThis.localStorage }});
if (s0 !== 'default' || sets !== 0) throw Error('did not restore default on key removal: ' + JSON.stringify({{ s0, sets }}));
"#
        );
        let output = crate::tests::bun::run(&check);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
