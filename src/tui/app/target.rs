//! The issue a write acts on, named when the popup that leads to it opens
//! (#294).
//!
//! A confirm, an input or an editor stays open while background events land,
//! and a refresh rebuilds the rows under it, so "the selected issue" at submit
//! time is not the issue the user was looking at when they opened it. Every
//! write therefore carries a `MutationTarget` captured at open, and `spawn.rs`
//! never reads the selection (`spawn_never_reads_the_selection` pins it).

use super::*;

/// One issue as a write sees it: the backend id, the owner/repo it lives in
/// (the issue's own, not the row group's) and its number, for status lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutationTarget {
    pub id: String,
    pub org: String,
    pub repo: String,
    pub number: u64,
}

impl MutationTarget {
    /// `repo#N`, the subject every status line names.
    pub fn label(&self) -> String {
        format!("{}#{}", self.repo, self.number)
    }
}

impl App {
    /// The selected issue as a write target. `None` on a header, a stub or an
    /// outside row, which are read-only.
    pub fn selected_target(&self) -> Option<MutationTarget> {
        let issue = self.selected_issue()?;
        let repo = self.selected_issue_repo()?;
        Some(MutationTarget {
            id: issue.id.clone(),
            org: self.org.clone(),
            repo: repo.repo.clone(),
            number: issue.number,
        })
    }

    /// A loaded issue by id, wherever the selection is.
    pub fn issue_by_id(&self, id: &str) -> Option<&Issue> {
        self.repos
            .iter()
            .flat_map(|r| r.issues.iter())
            .find(|i| i.id == id)
    }
}

#[cfg(test)]
impl MutationTarget {
    /// A target for an issue that is not loaded anywhere.
    pub fn fake(id: &str) -> Self {
        Self {
            id: id.into(),
            org: "org".into(),
            repo: "gone".into(),
            number: 99,
        }
    }
}

#[cfg(test)]
impl App {
    /// The write target of loaded issue `id`, wherever the selection is.
    pub fn target_of(&self, id: &str) -> MutationTarget {
        let (repo, issue) = self
            .repos
            .iter()
            .flat_map(|r| r.issues.iter().map(move |i| (r, i)))
            .find(|(_, i)| i.id == id)
            .expect("issue loaded");
        MutationTarget {
            id: issue.id.clone(),
            org: self.org.clone(),
            repo: repo.repo.clone(),
            number: issue.number,
        }
    }
}
