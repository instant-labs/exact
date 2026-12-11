use super::*;

impl<D: DataSource> Runner<D> {
    /// The kernel roots.
    pub fn roots(&self) -> Vec<ViewId> {
        self.tree.as_ref().map(Tree::roots).unwrap_or_default()
    }

    /// Commands produced since the last take.
    /// Surface inputs that changed since the last take — a canvas node's
    /// arguments, evaluated — published only from commits that applied
    /// (LLP 1009 D2). The host hands them to the app's GPU module.
    pub fn take_surface_updates(&mut self) -> Vec<SurfaceUpdate> {
        std::mem::take(&mut self.surfaces)
    }

    /// The commands actions emitted since the last take, and the runner's
    /// own scroll to a fragment once its route's content has arrived.
    pub fn take_commands(&mut self) -> Vec<Command> {
        self.fragment_command();
        std::mem::take(&mut self.commands)
    }

    /// The store's writes since the last take, in order, for the host to
    /// persist (LLP 1018 D1) — only from commits that applied.
    pub fn take_store_writes(&mut self) -> Vec<StoreWrite> {
        let writes = self.store.take_writes();
        self.presence_writes(writes)
    }

    /// Deterministic instance work counters, separate from layout and host costs.
    pub fn last_instance_work(&self) -> crate::instance::InstanceWork {
        self.tree
            .as_ref()
            .map(|tree| tree.last_work)
            .unwrap_or_default()
    }

    /// Evaluate every site on every update instead of only those whose
    /// inputs changed: the reference an incremental update must equal
    /// (the differential test runs both). A runtime switch, not a feature.
    pub fn set_full_evaluation(&mut self, full: bool) {
        self.full = full;
    }

    /// Rebind a list row that leaves the window to the item the window needs next, instead of destroying it and
    /// building one (LLP 1078; off by default). The receipts name every view of a rebound row `renewed`: a host that
    /// turns this on resets what it keeps by view for each of them, as for a new one.
    pub fn set_row_reuse(&mut self, on: bool) {
        self.reuse.scroll = on;
    }

    /// Whether an update failed after the tree began to change (see
    /// [`RunnerError::Poisoned`]).
    pub fn is_poisoned(&self) -> bool {
        self.poisoned
    }
    /// The auth sessions this runner keeps (LLP 1069.006; [`crate::auth`]).
    pub fn auth_mut(&mut self) -> &mut crate::auth::Sessions {
        &mut self.auth
    }
}
