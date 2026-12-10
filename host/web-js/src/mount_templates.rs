//! DOM mount functions preserve the lexical bindings of their region or parent node.
use super::Em;
use crate::code::{self, Scope};
use std::fmt::Write as _;

impl Em<'_> {
    pub(super) fn init_slice_nodes(&mut self) {
        self.slice_nodes = super::sites::sliceable_nodes(
            self.plan,
            self.sites,
            &self.parts,
            &self.panels,
            &self.routes,
            self.portals,
            |n| self.answers.status_owner(n),
        );
    }

    pub(super) fn take_parts(
        &mut self,
        i: u32,
    ) -> Result<exact_web::host::template::Parts, String> {
        if i == self.sites.root {
            self.parts[i as usize].clone()
        } else {
            self.parts[i as usize].take()
        }
        .ok_or_else(|| "no parts".into())
    }

    pub(super) fn control_site(&mut self, scope: &Scope, i: u32, elem: &str) {
        if scope.frames.iter().any(|f| f.item.is_some())
            && exact_runner::rows::replay_control(
                self.plan,
                &self.plan.node(exact_plan::NodesId(i)),
            )
            && self
                .plan
                .routes
                .iter()
                .any(|r| r.notfound || r.render != exact_plan::RenderPolicy::Client)
        {
            let record = self.uses.rt("controlSite");
            let site = self.site_number(scope, i);
            let _ = write!(self.out, "{record}({elem},{site});");
        }
    }

    fn sl_read_mask(&mut self, node: u32, scope: &Scope) -> String {
        match self.answers.node_read_mask(node) {
            super::answers::ReadMask::Opaque => String::new(),
            mask => format!(",{}", scope.operand(mask.to_js())),
        }
    }

    pub(super) fn mount_node(
        &mut self,
        node: u32,
        parent: &str,
        scope: &Scope,
    ) -> Result<(), String> {
        let slice = self
            .slice_nodes
            .get(node as usize)
            .copied()
            .unwrap_or(false);
        let shape = self.repeated_nodes.get(node as usize);
        let repeated = shape.is_some_and(|s| s.repeated);
        let has_slot = shape.is_some_and(|s| s.slot.is_some());
        if !repeated && !has_slot {
            if slice {
                let sl = self.uses.rt("sl");
                let rd = self.sl_read_mask(node, scope);
                let _ = write!(self.out, "{sl}({parent},p=>{{");
                self.node(node, "p", scope)?;
                let _ = write!(self.out, "}}{rd});");
                return Ok(());
            }
            return self.node(node, parent, scope).map(|_| ());
        }
        let saved = std::mem::take(&mut self.out);
        let outer = self.next_local_element.replace(0);
        let inner_scope = Scope {
            capture: true,
            ..scope.clone()
        };
        let slot = self.node(node, "p", &inner_scope)?;
        self.next_local_element = outer;
        let body = std::mem::replace(&mut self.out, saved);
        // Keeping both calls in the enclosing template lets repeated arms share
        // their captures and relocate their diagnostic sites together.
        let body = if let Some(slot) = slot {
            let frame = self.mount_templates.slot_frame(body);
            format!("{frame}{slot}")
        } else if slice {
            let sl = self.uses.rt("sl");
            let rd = self.sl_read_mask(node, &inner_scope);
            format!("{sl}(p,p=>{{{body}}}{rd});")
        } else {
            body
        };
        if slice && has_slot {
            let sl = self.uses.rt("sl");
            let rd = self.sl_read_mask(node, scope);
            let mount = self.mount_templates.mount("p", body, Some("p"), None);
            let _ = write!(self.out, "{sl}({parent},p=>{{{mount}}}{rd});");
        } else {
            let mount = self.mount_templates.mount("p", body, Some(parent), None);
            self.out.push_str(&mount);
        }
        Ok(())
    }

    pub(super) fn mount_children(
        &mut self,
        node: u32,
        parent: &str,
        scope: &Scope,
        same_scope: bool,
    ) -> Result<Option<String>, String> {
        let children = self.sites.of_node(node);
        let slot = self
            .repeated_nodes
            .get(node as usize)
            .and_then(|shape| shape.slot.clone());
        let Some(slot) = slot.filter(|_| same_scope && scope.capture) else {
            self.children(children, parent, scope)?;
            return Ok(None);
        };
        self.children(&children[..slot.start], parent, scope)?;
        let saved = std::mem::take(&mut self.out);
        let outer = self.next_local_element.replace(0);
        self.children(&children[slot.clone()], "p", scope)?;
        self.next_local_element = outer;
        let body = std::mem::replace(&mut self.out, saved);
        let callback = self.mount_templates.mount("p", body, None, None);
        write!(self.out, "\0slot:{parent}\0").unwrap();
        if slot.end < children.len() {
            let tail = Scope {
                capture_sites: true,
                ..scope.clone()
            };
            self.children(&children[slot.end..], parent, &tail)?;
        }
        Ok(Some(callback))
    }

    /// A shared program still reads this mount's bindings and starts a fresh budget on each call.
    pub(super) fn mount_function(
        &mut self,
        code: exact_plan::Code,
        scope: &Scope,
    ) -> Result<String, String> {
        let f = self.f(code, scope)?;
        if !f.starts_with("()=>{") {
            return Ok(f);
        }
        let call = self.mount_templates.expression(f["()=>".len()..].into());
        Ok(format!("()=>{call}"))
    }

    pub(super) fn attrs_js(&self, i: u32, attrs: &[(String, String)], scope: &Scope) -> String {
        if attrs.is_empty() && !self.site_attrs {
            return "0".to_string();
        }
        let mut out = String::with_capacity(attrs.len() * 32 + 24);
        out.push('{');
        for (idx, (k, v)) in attrs.iter().enumerate() {
            if idx != 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{}:{}",
                serde_json::to_string(k).unwrap(),
                scope.operand(serde_json::to_string(v).unwrap())
            );
        }
        if self.site_attrs {
            if !attrs.is_empty() {
                out.push(',');
            }
            out.push_str("\"data-site\":");
            if self.next_local_element.is_some() {
                out.push_str(&self.site_number(scope, i));
            } else {
                let _ = write!(out, "\"{i}\"");
            }
        }
        out.push('}');
        out
    }

    pub(super) fn site_number(&self, scope: &Scope, n: u32) -> String {
        if scope.capture_sites {
            scope.operand(n.to_string())
        } else if self.next_local_element.is_some() {
            format!("\0s{n}\0")
        } else {
            n.to_string()
        }
    }

    pub(super) fn site_evaluation(
        &self,
        scope: &Scope,
        n: u32,
        what: String,
        instance: bool,
    ) -> Scope {
        if self.next_local_element.is_none() {
            return code::evaluation(scope, format!("site {n} {what}"), instance);
        }
        let suffix = serde_json::to_string(&format!(" {what}")).unwrap();
        let label = format!(r#""site "+({})+{suffix}"#, self.site_number(scope, n));
        Scope {
            evaluation: Some((label, instance)),
            ..scope.clone()
        }
    }

    pub(super) fn status_scope(
        &mut self,
        node: u32,
        element: &str,
        status_owner: bool,
        dev_panel: bool,
        scope: &Scope,
        render: impl FnOnce(&mut Self, &Scope, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        // The caller resolves a slot's call in its own scope and templates. A status
        // owner opens another scope, and a development lazy container other templates.
        let same_scope = !status_owner && !dev_panel;
        if status_owner && !dev_panel {
            let mut inner = scope.clone();
            std::rc::Rc::make_mut(&mut inner.status_owners).insert(
                node,
                (element.to_string(), self.mount_templates.scope_depth + 1),
            );
            self.mount_templates.scope_depth += 1;
            let result = render(self, &inner, same_scope);
            self.mount_templates.scope_depth -= 1;
            return result;
        }
        self.template_scope(status_owner || dev_panel, |em| {
            render(em, scope, same_scope)
        })
    }

    /// Descendant arms may close over bindings introduced here, including a
    /// keyed row's getters or the DOM element that owns a navigation status.
    pub(super) fn template_scope(
        &mut self,
        new_scope: bool,
        render: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if !new_scope {
            return render(self);
        }
        let depth = self.mount_templates.scope_depth + 1;
        let outer = std::mem::replace(
            &mut self.mount_templates,
            super::templates::Templates::mounts(depth),
        );
        let saved = std::mem::take(&mut self.out);
        render(self)?;
        let built = std::mem::replace(&mut self.out, saved);
        let templates = std::mem::replace(&mut self.mount_templates, outer);
        let (declarations, view) = templates.render(built, self.next_local_element.is_some(), "$v");
        if declarations.is_empty() {
            self.out.push_str(&view);
        } else {
            write!(self.out, "{{{declarations}{view}}}").unwrap();
        }
        Ok(())
    }
}
