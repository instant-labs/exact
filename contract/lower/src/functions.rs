//! Sharing a body changes its storage. Every use still pays the inline work budget.
use super::{
    compile_value, err, Asm, BinOp, Expr, FnBudget, LowerError, Lowerer, Ref, Scope, Span, Ty,
    UnOp, MAX_FN_STEPS,
};
use contract_syntax::{Component, File, FnDecl};
use contract_types::Shapes;

// Size of the inline arithmetic, excluding arguments and their bindings.
fn arithmetic_bytes(f: &FnDecl, shapes: &Shapes) -> Option<usize> {
    let (params, ret) = shapes.fns.get(&f.name)?;
    if params.is_empty()
        || params.len() > u16::MAX as usize
        || params.iter().chain([ret]).any(|t| *t != Ty::Number)
    {
        return None;
    }
    let mut bytes = 0;
    for expr in f.body.walk() {
        bytes += match expr {
            Expr::Number(..) => 9,
            Expr::Ident(name, _) if f.params.iter().any(|p| p.name == *name) => 3,
            Expr::Unary(UnOp::Neg, ..)
            | Expr::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem, ..) => 1,
            _ => return None,
        };
    }
    Some(bytes)
}

impl FnBudget {
    pub(crate) fn new(
        file: &File,
        root: &Component,
        compiled: Option<&crate::components::Prepared>,
        shapes: &Shapes,
    ) -> Self {
        // EXCL readers admit only the collection body tables.
        if !file.collections().is_empty() {
            return Self::default();
        }
        let mut candidates: std::collections::HashMap<_, _> = file
            .fns
            .iter()
            .filter_map(|f| {
                let bytes = arithmetic_bytes(f, shapes)?;
                // A forwarded argument can cost a LoadLocal where inlining reused the local.
                let saving = bytes.checked_sub(5 + 3 * f.params.len())?;
                Some((f.name.as_str(), (bytes, saving, 0usize)))
            })
            .collect();
        let mut budget = Self::default();
        if !candidates.is_empty() {
            // Count a retained component once per emitted body, regardless of its use count.
            let mut bodies = vec![root];
            if let Some(prep) = compiled {
                let called: std::collections::HashMap<_, _> =
                    prep.called.iter().map(|c| (&c.name, c)).collect();
                bodies.extend(prep.defs.keys().map(|(name, _)| called[name]));
            }
            for e in contract_types::routes::component_expressions(bodies.into_iter()) {
                if let Expr::Call(name, _, _) = e {
                    if let Some((_, _, count)) = candidates.get_mut(name.as_str()) {
                        *count += 1;
                    }
                }
            }
            // Budget for the whole extension even when another table already
            // pays for the 17-byte header. Directory, digest, row and Return
            // cost another 4 + 9 + 10 + 1 bytes.
            for (name, (bytes, saving, count)) in candidates {
                if count.saturating_mul(saving) > bytes + 41 {
                    budget.shared.insert(name.to_owned(), None);
                }
            }
        }
        budget
    }

    pub(super) fn charge(&mut self, steps: u32, span: Span) -> Result<(), LowerError> {
        if steps > MAX_FN_STEPS - self.steps {
            return err(
                "lower-fn-size",
                format!("`fn` expansion exceeded {MAX_FN_STEPS} steps: move shared work into a `derive`"),
                span,
            );
        }
        self.steps += steps;
        Ok(())
    }
}

pub(super) fn call(
    l: &mut Lowerer<'_>,
    asm: &mut Asm,
    f: &FnDecl,
    span: Span,
) -> Result<Ty, LowerError> {
    let id = if let Some((id, steps)) = l.fn_budget.shared[&f.name] {
        l.fn_budget.charge(steps, span)?;
        id
    } else {
        let params = f
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.clone(), Ref::Local(i as u32), Ty::Number))
            .collect();
        let mut scope = Scope::default();
        scope.push(params);
        let arity = f.params.len() as u16;
        let mut body = Asm::new();
        let before = l.fn_budget.steps;
        let mut locals = arity;
        compile_value(l, &mut body, &f.body, &scope, &mut locals, false)?;
        let code = l.b.code(body);
        let id = l.b.function(arity, code);
        let cost = l.fn_budget.steps - before;
        l.fn_budget.shared.insert(f.name.clone(), Some((id, cost)));
        id
    };
    asm.call_fn(id);
    Ok(Ty::Number)
}

/// Name each body that the plan holds more than once, the largest savings first. A script can
/// then hold it once.
pub(crate) fn outline(l: &mut Lowerer<'_>) {
    let mut outlines = Vec::new();
    for (name, count) in std::mem::take(&mut l.fn_budget.expanded) {
        if count < 2 {
            continue;
        }
        let (f, body) = l.fns[name.as_str()];
        let types = l.types.shapes.fns[&name].0.clone();
        let options = types.iter().map(|ty| matches!(ty, Ty::Option(_))).collect();
        let params = f.params.iter().zip(types).enumerate();
        let mut scope = Scope::default();
        scope.push(
            params
                .map(|(i, (p, ty))| (p.name.clone(), Ref::Local(i as u32), ty))
                .collect(),
        );
        (l.fn_budget.expansions, l.fn_budget.steps) = (0, 0);
        l.fn_budget.depth = 1;
        let mut asm = Asm::new();
        let mut locals = f.params.len() as u16;
        let compiled = compile_value(l, &mut asm, body, &scope, &mut locals, false);
        l.fn_budget.depth = 0;
        if compiled.is_ok() {
            outlines.push((count * asm.position(), options, asm));
        }
    }
    outlines.sort_by_key(|&(bytes, ..)| std::cmp::Reverse(bytes));
    for (_, options, asm) in outlines {
        l.b.outline(options, asm);
    }
}

/// Whether the app can read the HTML of a paste: some value's `html`, or an event that it sends to
/// a source, whole or inside another value. A host reads the clipboard's HTML only where the plan's `ClipboardEvent` has the
/// field.
pub(crate) fn reads_paste_html(file: &File, types: &contract_types::Types) -> bool {
    let components = file.components.iter().chain(&file.members);
    contract_types::routes::component_expressions(components)
        .chain(file.fns.iter().flat_map(|f| f.body.walk()))
        .any(|e| matches!(e, Expr::Member(_, field, _) if field == "html"))
        || (types.components.iter().flat_map(|c| c.sources.values()))
            .flat_map(|(params, _)| params)
            .any(|ty| crate::sites::carries("ClipboardEvent", ty, &types.shapes))
}
