use super::*;

impl PlanBuilder {
    /// A compiled-once Contract `fn`, run by `Opcode::CallFn` with its arguments as locals.
    pub fn function(&mut self, arity: u16, body: Code) -> FunctionsId {
        self.plan.functions.push(FunctionsRow { arity, body });
        FunctionsId(self.plan.functions.len() as u32 - 1)
    }

    /// A Contract `fn` that this plan holds expanded at several calls.
    pub fn outline(&mut self, options: Box<[bool]>, body: Asm) {
        let body = body.finish().into();
        let outline = crate::outlines::Outline { options, body };
        self.plan.outlines.0.push(outline);
    }
}
