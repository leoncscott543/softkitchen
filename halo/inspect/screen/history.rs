//! A chronological selection for one directory or file, including earlier
//! revisions. Only a direct input or a line witness brings other work into a
//! path. Unattributed rows remain available in the unfiltered stream.
use super::{Id, Kind, Pool, Query, source};
use halo_core::Relation;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Layer {
    #[default]
    All,
    Code,
    Runs,
    Data,
}

impl Layer {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Code,
            Self::Code => Self::Runs,
            Self::Runs => Self::Data,
            Self::Data => Self::All,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Code => "Code",
            Self::Runs => "Runs",
            Self::Data => "Data",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Step {
    pub target: u32,
    pub claim: u32,
    pub file: u32,
}

#[derive(Default)]
pub(super) struct History {
    path: String,
    cut: u32,
    pub layer: Layer,
    rows: Vec<Step>,
}

impl History {
    pub fn select(&mut self, layer: Layer) {
        if self.layer == layer {
            return;
        }
        self.layer = layer;
        self.cut = 0;
        self.rows.clear();
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn row(&self, n: usize) -> Option<Step> {
        self.rows
            .len()
            .checked_sub(n.checked_add(1)?)
            .map(|i| self.rows[i])
    }

    pub fn sync(&mut self, p: &Pool, path: &str, cut: u32) {
        if self.cut > cut || path != self.path {
            self.rows.clear();
            self.cut = 0;
            self.path = path.to_owned();
        }
        if self.cut == cut {
            return;
        }
        let old = self.rows.len();
        let mut push = |file: Id, target: Id, claim: Option<Id>| {
            let name = p.get(file).unwrap().name;
            if path == "."
                || name == path
                || name.strip_prefix(path).is_some_and(|s| s.starts_with('/'))
            {
                self.rows.push(Step {
                    file: file.number(),
                    target: target.number(),
                    claim: claim.map_or(0, Id::number),
                });
            }
        };
        let mut q = Query {
            after: self.cut,
            at: Some(cut),
            ..Query::default()
        };
        if self.layer == Layer::All {
            for kind in [Kind::File, Kind::Removed, Kind::Gap] {
                q.kind = Some(kind);
                for id in p.select(&q) {
                    if kind != Kind::Gap
                        || p.head_at(p.get(id).unwrap().name, id.number()) == Some(id)
                    {
                        push(id, id, None);
                    }
                }
            }
        }
        q.kind = None;
        for rel in [Relation::Corresponds, Relation::Input, Relation::Output] {
            if !matches!(self.layer, Layer::All | Layer::Data) && rel != Relation::Corresponds {
                continue;
            }
            q.relation = Some(rel);
            for edge in p.select(&q) {
                let l = p.get(edge).unwrap().link.unwrap();
                if rel == Relation::Corresponds {
                    if self.layer == Layer::Data || p.get(l.to).unwrap().kind != Kind::Line {
                        continue;
                    }
                    let r = p.get(l.from).unwrap();
                    let run = r.kind == Kind::Operation && r.ty == "execution";
                    if (self.layer == Layer::Runs && !run) || (self.layer == Layer::Code && run) {
                        continue;
                    }
                    if let Some((file, _)) = source::origin(p, l.to, cut) {
                        push(file, l.from, Some(edge));
                    }
                } else if p.get(l.from).unwrap().kind == Kind::File {
                    // A run declaration consumes a source. It belongs in the
                    // full history, never among the run's reported values.
                    if self.layer == Layer::All {
                        push(l.from, l.to, Some(edge));
                    }
                } else {
                    let (op, data) = if rel == Relation::Input {
                        (l.to, l.from)
                    } else {
                        (l.from, l.to)
                    };
                    if self.layer == Layer::Data
                        && !matches!(
                            p.get(data).unwrap().kind,
                            Kind::Data | Kind::Series | Kind::Sample
                        )
                    {
                        continue;
                    }
                    if let Some((file, _)) = source::origin(p, op, cut) {
                        push(file, data, Some(edge));
                    }
                }
            }
        }
        self.rows[old..].sort_unstable_by_key(|r| r.claim.max(r.target));
        self.cut = cut;
    }
}
