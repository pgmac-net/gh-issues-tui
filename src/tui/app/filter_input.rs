use super::prelude::*;

/// Applying edits from the filter editor to `Filters`, and the toggles
/// that clear or restore them.
impl App {
    /// Apply the submitted input buffer according to the active input kind.
    /// Returns the action the event loop must run, if any.
    pub fn apply_filter_input(&mut self, kind: InputKind, value: &str) {
        match kind {
            InputKind::Search => self.set_text_filter(value.to_string()),
            InputKind::FilterField(field) => {
                let v = value.trim().to_string();
                match field {
                    FilterField::Text => self.set_text_filter(v),
                    FilterField::Repo => self.filters.repo = v,
                    FilterField::Assignee => self.filters.assignee = v,
                    FilterField::Author => self.filters.author = v,
                    FilterField::Label => self.filters.label = parse_filter_list(&v).into(),
                    FilterField::Priority => self.filters.priority = parse_filter_list(&v).into(),
                    FilterField::Status => self.filters.status = parse_filter_list(&v).into(),
                    FilterField::CreatedAfter => self.filters.created_after = parse_date(&v),
                    FilterField::CreatedBefore => self.filters.created_before = parse_date(&v),
                    FilterField::UpdatedAfter => self.filters.updated_after = parse_date(&v),
                    FilterField::UpdatedBefore => self.filters.updated_before = parse_date(&v),
                    FilterField::ClosedAfter => self.filters.closed_after = parse_date(&v),
                    FilterField::ClosedBefore => self.filters.closed_before = parse_date(&v),
                    FilterField::Project => self.set_project_filter(&v),
                    FilterField::ProjectStatus => {
                        self.set_project_statuses(parse_filter_list(&v).into())
                    }
                    // "hide empty repos" toggles in place, never via input.
                    FilterField::HideEmpty => {}
                }
            }
            _ => {}
        }
        self.rebuild_rows();
        self.expand_single_visible();
    }

    /// Commit a multi-select filter field and recompute the visible rows.
    /// Empty picks clear the filter; a plain list of values is includes.
    pub fn apply_multi_filter(&mut self, field: FilterField, picks: impl Into<Picks>) {
        let picks = picks.into();
        match field {
            FilterField::Label => self.filters.label = picks,
            FilterField::Priority => self.filters.priority = picks,
            FilterField::Status => self.filters.status = picks,
            FilterField::ProjectStatus => self.set_project_statuses(picks),
            FilterField::Text
            | FilterField::Repo
            | FilterField::Assignee
            | FilterField::Author
            | FilterField::CreatedAfter
            | FilterField::CreatedBefore
            | FilterField::UpdatedAfter
            | FilterField::UpdatedBefore
            | FilterField::ClosedAfter
            | FilterField::ClosedBefore
            | FilterField::Project
            | FilterField::HideEmpty => return,
        }
        self.rebuild_rows();
        self.expand_single_visible();
    }

    /// A multi-select field's current picks, marked when its picker opens.
    pub fn multi_filter_values(&self, field: FilterField) -> Picks {
        match field {
            FilterField::Label => self.filters.label.clone(),
            FilterField::Priority => self.filters.priority.clone(),
            FilterField::Status => self.filters.status.clone(),
            FilterField::ProjectStatus => self
                .filters
                .project
                .as_ref()
                .map(|p| p.statuses.clone())
                .unwrap_or_default(),
            FilterField::Text
            | FilterField::Repo
            | FilterField::Assignee
            | FilterField::Author
            | FilterField::CreatedAfter
            | FilterField::CreatedBefore
            | FilterField::UpdatedAfter
            | FilterField::UpdatedBefore
            | FilterField::ClosedAfter
            | FilterField::ClosedBefore
            | FilterField::Project
            | FilterField::HideEmpty => Picks::default(),
        }
    }

    pub fn current_filter_value(&self, field: FilterField) -> String {
        let d = |o: Option<NaiveDate>| o.map(|d| d.to_string()).unwrap_or_default();
        match field {
            FilterField::Text => self.filters.text.clone(),
            FilterField::Repo => self.filters.repo.clone(),
            FilterField::Assignee => self.filters.assignee.clone(),
            FilterField::Author => self.filters.author.clone(),
            FilterField::Label => self.filters.label.summary(),
            FilterField::Priority => self.filters.priority.summary(),
            FilterField::Status => self.filters.status.summary(),
            FilterField::CreatedAfter => d(self.filters.created_after),
            FilterField::CreatedBefore => d(self.filters.created_before),
            FilterField::UpdatedAfter => d(self.filters.updated_after),
            FilterField::UpdatedBefore => d(self.filters.updated_before),
            FilterField::ClosedAfter => d(self.filters.closed_after),
            FilterField::ClosedBefore => d(self.filters.closed_before),
            FilterField::Project => self
                .filters
                .project
                .as_ref()
                .map(|p| p.project.label())
                .unwrap_or_default(),
            FilterField::ProjectStatus => match &self.filters.project {
                Some(p) => p.statuses.summary(),
                None => "choose a project first".to_string(),
            },
            FilterField::HideEmpty => {
                if self.filters.hide_empty { "yes" } else { "no" }.to_string()
            }
        }
    }

    /// Set the project Status sub-filter (#290). Without a project there is
    /// nothing to set it on: the row refuses before this is reached.
    fn set_project_statuses(&mut self, picks: Picks) {
        if let Some(p) = self.filters.project.as_mut() {
            p.statuses = picks;
        }
    }

    /// Enter on the `project status` row (#290): its picker, or why not.
    /// Returns whether the picker may open.
    pub fn project_status_ready(&mut self) -> bool {
        match &self.filters.project {
            None => self.status = Some("project status: choose a project first".into()),
            Some(p) if p.items.is_none() => {
                self.status = Some("project status: the project is still loading".into())
            }
            Some(_) => return true,
        }
        false
    }

    /// Flip the hide-empty-repos filter and recompute the rows.
    pub fn toggle_hide_empty(&mut self) {
        self.filters.hide_empty = !self.filters.hide_empty;
        self.rebuild_rows();
        self.expand_single_visible();
    }

    /// Clear the filter editor back to its defaults — the hide-empty
    /// toggle returns to the *config* default, not blanket false.
    pub fn clear_filters(&mut self) {
        self.filters.clear();
        // The text just went, so an in-flight semantic search is now stale.
        self.invalidate_search();
        self.filters.hide_empty = self.hide_empty_default;
    }

    /// Whether the filters-active indicator should show: any text/date
    /// filter set, or the hide-empty toggle moved off its config default.
    pub fn filters_active(&self) -> bool {
        self.filters.is_active() || self.filters.hide_empty != self.hide_empty_default
    }

    /// Set the config-derived default for the hide-empty filter, applying
    /// it to the live filter too (called once at startup).
    pub fn set_hide_empty_default(&mut self, hide: bool) {
        self.hide_empty_default = hide;
        self.filters.hide_empty = hide;
    }
}
