use super::{enums, Ty};

impl std::fmt::Display for Ty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ty::Number => write!(f, "number"),
            Ty::String => write!(f, "string"),
            Ty::Enum(e) => enums::fmt_ty(e, f),
            Ty::Bool => write!(f, "bool"),
            Ty::Unit => write!(f, "unit"),
            Ty::Option(t) => write!(f, "option<{t}>"),
            Ty::List(t) => write!(f, "{t}[]"),
            Ty::Record(n) => write!(f, "{n}"),
            Ty::Action(ps) => write!(
                f,
                "action({})",
                ps.iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Ty::Unknown => write!(f, "?"),
        }
    }
}

impl Ty {
    /// Whether a finite vocabulary is present, including under option/list/action.
    pub fn contains_enum(&self) -> bool {
        enums::contains(self)
    }
    /// An ordinary string, including a finite string vocabulary.
    pub fn is_string(&self) -> bool {
        matches!(self, Ty::String | Ty::Enum(_))
    }
    /// Whether any `?` remains.
    pub fn is_complete(&self) -> bool {
        match self {
            Ty::Unknown => false,
            Ty::Option(t) | Ty::List(t) => t.is_complete(),
            Ty::Action(ps) => ps.iter().all(Ty::is_complete),
            _ => true,
        }
    }
    /// The most specific type both agree on, or `None` when they conflict.
    pub fn unify(&self, other: &Ty) -> Option<Ty> {
        match (self, other) {
            (Ty::String, Ty::Enum(_)) | (Ty::Enum(_), Ty::String) => Some(Ty::String),
            (Ty::Enum(a), Ty::Enum(b)) => Some(Ty::Enum(enums::unify(a, b))),
            (Ty::Unknown, t) | (t, Ty::Unknown) => Some(t.clone()),
            (Ty::Option(a), Ty::Option(b)) => a.unify(b).map(|t| Ty::Option(Box::new(t))),
            (Ty::List(a), Ty::List(b)) => a.unify(b).map(|t| Ty::List(Box::new(t))),
            // A bare `action` prop (no parameter list) accepts an action of any arity.
            (Ty::Action(a), Ty::Action(b)) if a.is_empty() => Some(Ty::Action(b.clone())),
            (Ty::Action(a), Ty::Action(b)) if b.is_empty() => Some(Ty::Action(a.clone())),
            (Ty::Action(a), Ty::Action(b)) if a.len() == b.len() => a
                .iter()
                .zip(b)
                .map(|(x, y)| x.unify(y))
                .collect::<Option<Vec<_>>>()
                .map(Ty::Action),
            (a, b) if a == b => Some(a.clone()),
            _ => None,
        }
    }
    /// Whether a value of this type may be passed where the roster spells `spec`.
    pub fn matches_roster(&self, spec: &str) -> bool {
        match spec {
            "number" => *self == Ty::Number,
            "number | string" => matches!(self, Ty::Number | Ty::String | Ty::Enum(_)),
            "string" => matches!(self, Ty::String | Ty::Enum(_)),
            "bool" => *self == Ty::Bool,
            "any" => matches!(
                self,
                Ty::Number | Ty::String | Ty::Enum(_) | Ty::Bool | Ty::List(_)
            ),
            "list<number>" => {
                matches!(self, Ty::List(t) if matches!(**t, Ty::Number | Ty::Unknown))
            }
            _ => *self == Self::from_roster(spec) && *self != Ty::Unknown,
        }
    }
    /// The roster's return spelling as a type.
    pub fn from_roster(spec: &str) -> Ty {
        match spec {
            "number" => Ty::Number,
            "string" => Ty::String,
            "bool" => Ty::Bool,
            "Router" | "Entry" | "Geometry" | "SharedFiles" => Ty::Record(spec.into()),
            "list<Entry>" => Ty::List(Box::new(Ty::Record("Entry".into()))),
            "list<string>" => Ty::List(Box::new(Ty::String)),
            "list<number>" => Ty::List(Box::new(Ty::Number)),
            "option<string>" => Ty::Option(Box::new(Ty::String)),
            "option<ScrollMetrics>" => Ty::Option(Box::new(Ty::Record("ScrollMetrics".into()))),
            "option<number>" => Ty::Option(Box::new(Ty::Number)),
            _ => Ty::Unknown,
        }
    }
}
