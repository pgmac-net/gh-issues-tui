//! A multi-select filter's value (#285): what it includes, what it excludes.
//!
//! Every multi-select filter row (label, priority, status, project status)
//! holds one, and [`Picks::passes`] is the only rule for all of them.

/// Values picked `[x]` (include) and `[-]` (exclude) in a filter picker.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picks {
    /// At least one of these must match; empty asks for nothing.
    pub include: Vec<String>,
    /// None of these may match. Beats `include`.
    pub exclude: Vec<String>,
}

impl Picks {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }

    /// Whether an item passes, given `has`: does the item have this value?
    pub fn passes(&self, has: impl Fn(&str) -> bool) -> bool {
        !self.exclude.iter().any(|v| has(v))
            && (self.include.is_empty() || self.include.iter().any(|v| has(v)))
    }

    /// The filter editor's wording: `bug, -security`.
    pub fn summary(&self) -> String {
        let excluded = self.exclude.iter().map(|v| format!("-{v}"));
        let all: Vec<String> = self.include.iter().cloned().chain(excluded).collect();
        all.join(", ")
    }

    /// The same picks in name order, for a saved layout.
    #[must_use]
    pub fn sorted(&self) -> Self {
        let mut out = self.clone();
        out.include.sort();
        out.exclude.sort();
        out
    }
}

/// Plain values are includes.
impl From<Vec<String>> for Picks {
    fn from(include: Vec<String>) -> Self {
        Self {
            include,
            exclude: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picks(include: &[&str], exclude: &[&str]) -> Picks {
        let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
        Picks {
            include: own(include),
            exclude: own(exclude),
        }
    }

    fn passes(p: &Picks, item: &[&str]) -> bool {
        p.passes(|v| item.contains(&v))
    }

    #[test]
    fn any_include_matches_and_no_picks_pass_everything() {
        assert!(passes(&picks(&[], &[]), &[]));
        let p = picks(&["bug", "rust"], &[]);
        assert!(passes(&p, &["rust"]));
        assert!(!passes(&p, &["docs"]));
        assert!(!passes(&p, &[]));
    }

    #[test]
    fn exclude_alone_passes_everything_else() {
        let p = picks(&[], &["security"]);
        assert!(passes(&p, &[]));
        assert!(passes(&p, &["bug"]));
        assert!(!passes(&p, &["bug", "security"]));
    }

    #[test]
    fn exclude_beats_include() {
        let p = picks(&["bug"], &["security"]);
        assert!(passes(&p, &["bug"]));
        assert!(!passes(&p, &["bug", "security"]));
        assert!(!passes(&p, &["docs"]), "the include still has to match");
    }

    #[test]
    fn the_summary_marks_excludes() {
        assert_eq!(picks(&["bug"], &["security"]).summary(), "bug, -security");
        assert_eq!(picks(&[], &[]).summary(), "");
    }
}
