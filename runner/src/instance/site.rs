use super::*;

impl NodeInst {
    pub(super) fn site(
        &self,
        view: ViewId,
        path: &mut Vec<InstanceStep>,
    ) -> Option<(NodesId, u32)> {
        if self.view == view {
            return Some((self.node, self.tuple));
        }
        if let Some(list) = self.list() {
            if let Some(found) = list.site(view, path) {
                return Some(found);
            }
        }
        for c in self.children.iter() {
            let found = match c {
                Child::Node(n) => n.site(view, path),
                Child::Region(r) => r.site(view, path),
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }
}

impl RegionInst {
    pub(super) fn site(
        &self,
        view: ViewId,
        path: &mut Vec<InstanceStep>,
    ) -> Option<(NodesId, u32)> {
        let walk = |roots: &[Child], path: &mut Vec<InstanceStep>| -> Option<(NodesId, u32)> {
            roots.iter().find_map(|c| match c {
                Child::Node(n) => n.site(view, path),
                Child::Region(r) => r.site(view, path),
            })
        };
        let region = self.region;
        match &self.active {
            Active::Arm { roots, arm, .. } => {
                path.push(InstanceStep::Arm { region, arm: *arm });
                walk(roots, path).or_else(|| {
                    path.pop();
                    None
                })
            }
            Active::Rows { rows } => {
                for r in rows {
                    path.push(InstanceStep::Row {
                        region,
                        key: r.key.clone(),
                    });
                    if let Some(found) = walk(&r.roots, path) {
                        return Some(found);
                    }
                    path.pop();
                }
                None
            }
        }
    }
}
