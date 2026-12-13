//! The project filter's reads (#286): an owner's ProjectsV2, and what one of
//! them holds.
//!
//! Both are queries of their own, never part of the issue list's. A token
//! without `read:project` fails any query that names a project field, so
//! keeping them apart means such a token loses the project filter and
//! nothing else. Items are read from the project's side: membership is one
//! paged walk of the project, not a `projectItems` connection on every issue,
//! which the bulk query's per-slot billing forbids (`docs/graphql-api-cost.md`).

use serde::Deserialize;
use serde_json::{Value, json};

use crate::provider::error::{ProviderError, Result};
use crate::provider::http::parse_at;
use crate::provider::types::{ProjectItems, ProjectRef};

use super::Client;
use super::client::scope_reason;

/// The scope every project read needs.
const READ_PROJECT: &str = "read:project";

/// The owner's projects, open and closed; the caller drops closed ones.
/// `ProjectV2Owner` covers organisations and users alike, as
/// `repositoryOwner` does for the issue list.
pub(super) const PROJECTS_QUERY: &str = "query($org: String!, $cursor: String) {
  rateLimit { cost }
  repositoryOwner(login: $org) {
    ... on ProjectV2Owner {
      projectsV2(first: 100, after: $cursor, orderBy: {field: NUMBER, direction: ASC}) {
        pageInfo { hasNextPage endCursor }
        nodes { number title closed }
      }
    }
  }
}";

/// One page of a project's items: each item's content type, the issue's node
/// id when it is one, and its `Status` value. No connection inside an item,
/// so a page of 100 costs about one point.
pub(super) const PROJECT_ITEMS_QUERY: &str =
    "query($org: String!, $number: Int!, $cursor: String) {
  rateLimit { cost }
  repositoryOwner(login: $org) {
    ... on ProjectV2Owner {
      projectV2(number: $number) {
        field(name: \"Status\") {
          ... on ProjectV2SingleSelectField { options { name } }
        }
        items(first: 100, after: $cursor) {
          pageInfo { hasNextPage endCursor }
          nodes {
            content { __typename ... on Issue { id } }
            fieldValueByName(name: \"Status\") {
              ... on ProjectV2ItemFieldSingleSelectValue { name }
            }
          }
        }
      }
    }
  }
}";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectsConn {
    page_info: PageInfo,
    nodes: Vec<Option<ProjectNode>>,
}

#[derive(Debug, Deserialize)]
struct ProjectNode {
    number: u64,
    title: String,
    closed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemsConn {
    page_info: PageInfo,
    nodes: Vec<Option<ItemNode>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemNode {
    /// `None` for an item the token cannot see.
    content: Option<Content>,
    /// `None` when the item has no Status, or the project no such field.
    field_value_by_name: Option<StatusValue>,
}

#[derive(Debug, Deserialize)]
struct Content {
    #[serde(rename = "__typename")]
    typename: String,
    id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StatusValue {
    /// Absent when the field is not a single-select (the fragment's
    /// selection is then empty).
    name: Option<String>,
}

impl Client {
    /// The open projects `org` owns, by number (#286).
    pub async fn projects(&self, org: &str) -> Result<Vec<ProjectRef>> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let data = self
                .graphql(PROJECTS_QUERY, json!({ "org": org, "cursor": cursor }))
                .await
                .map_err(scoped)?;
            let conn: ProjectsConn = parse_at(&owner(&data, org)?, &["projectsV2"])?;
            out.extend(
                conn.nodes
                    .into_iter()
                    .flatten()
                    .filter(|p| !p.closed)
                    .map(|p| ProjectRef {
                        number: p.number,
                        title: p.title,
                    }),
            );
            if !conn.page_info.has_next_page {
                return Ok(out);
            }
            cursor = conn.page_info.end_cursor;
        }
    }

    /// Everything project `number` of `org` holds (#286).
    pub async fn project_items(&self, org: &str, number: u64) -> Result<ProjectItems> {
        let mut items = ProjectItems::default();
        let mut cursor: Option<String> = None;
        loop {
            let data = self
                .graphql(
                    PROJECT_ITEMS_QUERY,
                    json!({ "org": org, "number": number, "cursor": cursor }),
                )
                .await
                .map_err(scoped)?;
            let owner = owner(&data, org)?;
            if owner.get("projectV2").is_none_or(Value::is_null) {
                return Err(ProviderError::NotFound(format!(
                    "no project #{number} in {org}"
                )));
            }
            if cursor.is_none() {
                items.statuses = status_options(&owner);
            }
            let conn: ItemsConn = parse_at(&owner, &["projectV2", "items"])?;
            fold_items(&mut items, conn.nodes);
            if !conn.page_info.has_next_page {
                return Ok(items);
            }
            cursor = conn.page_info.end_cursor;
        }
    }
}

/// The `repositoryOwner` object, or why there is none.
fn owner(data: &Value, org: &str) -> Result<Value> {
    match data.get("repositoryOwner") {
        Some(v) if !v.is_null() => Ok(v.clone()),
        _ => Err(ProviderError::Shape(format!("no such org or user: {org}"))),
    }
}

/// Add one page of items: issues by id with their Status, everything else
/// (pull requests, drafts, items hidden from the token) counted.
fn fold_items(items: &mut ProjectItems, nodes: Vec<Option<ItemNode>>) {
    for node in nodes {
        let issue_id = node.as_ref().and_then(|n| {
            n.content
                .as_ref()
                .filter(|c| c.typename == "Issue")
                .and_then(|c| c.id.clone())
        });
        match (issue_id, node) {
            (Some(id), Some(n)) => {
                let status = n.field_value_by_name.and_then(|s| s.name);
                items.issues.insert(id, status);
            }
            _ => items.other += 1,
        }
    }
}

/// The project's `Status` options in board order (#288): none when there
/// is no such field, or it is not single-select (the fragment then selects
/// nothing).
fn status_options(owner: &Value) -> Vec<String> {
    owner
        .pointer("/projectV2/field/options")
        .and_then(Value::as_array)
        .map(|opts| {
            opts.iter()
                .filter_map(|o| o.get("name").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// A missing `read:project` becomes [`ProviderError::MissingScope`], which
/// says how to add it; anything else passes through.
fn scoped(e: ProviderError) -> ProviderError {
    if scope_reason(&e, READ_PROJECT) == format!("token lacks {READ_PROJECT}") {
        ProviderError::MissingScope(READ_PROJECT)
    } else {
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(v: Value) -> Vec<Option<ItemNode>> {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn items_keep_issues_with_their_status_and_count_the_rest() {
        let mut items = ProjectItems::default();
        fold_items(
            &mut items,
            nodes(json!([
                { "content": { "__typename": "Issue", "id": "I_1" },
                  "fieldValueByName": { "name": "Backlog" } },
                { "content": { "__typename": "Issue", "id": "I_2" },
                  "fieldValueByName": null },
                { "content": { "__typename": "PullRequest", "id": "PR_1" },
                  "fieldValueByName": { "name": "Done" } },
                { "content": { "__typename": "DraftIssue" }, "fieldValueByName": null },
                { "content": null, "fieldValueByName": null },
                null,
            ])),
        );
        assert_eq!(items.issues.get("I_1"), Some(&Some("Backlog".into())));
        assert_eq!(items.issues.get("I_2"), Some(&None));
        assert!(!items.issues.contains_key("PR_1"));
        assert_eq!(items.other, 4);
        assert_eq!(items.total(), 6);
    }

    #[test]
    fn a_status_field_that_is_not_single_select_reads_as_unset() {
        let mut items = ProjectItems::default();
        fold_items(
            &mut items,
            nodes(json!([{ "content": { "__typename": "Issue", "id": "I_1" },
                           "fieldValueByName": {} }])),
        );
        assert_eq!(items.issues.get("I_1"), Some(&None));
    }

    #[test]
    fn a_missing_read_project_scope_names_the_fix() {
        let e = ProviderError::Api(
            "Your token has not been granted the required scopes to execute this query. \
             The 'projectsV2' field requires one of the following scopes: ['read:project'], \
             but your token has only been granted the: ['repo'] scopes."
                .into(),
        );
        let mapped = scoped(e);
        assert!(matches!(
            mapped,
            ProviderError::MissingScope("read:project")
        ));
        assert_eq!(
            mapped.to_string(),
            "token lacks read:project: gh auth refresh -s read:project"
        );
    }

    #[test]
    fn status_options_keep_the_projects_order() {
        let owner = json!({ "projectV2": { "field": { "options": [
            { "name": "Backlog" }, { "name": "In Progress" }, { "name": "Done" }
        ] } } });
        assert_eq!(
            status_options(&owner),
            vec!["Backlog", "In Progress", "Done"]
        );
        // No Status field, or one that is not single-select.
        assert!(status_options(&json!({ "projectV2": { "field": null } })).is_empty());
        assert!(status_options(&json!({ "projectV2": { "field": {} } })).is_empty());
    }

    #[test]
    fn other_errors_pass_through() {
        let mapped = scoped(ProviderError::Api("boom".into()));
        assert!(matches!(mapped, ProviderError::Api(m) if m == "boom"));
    }

    #[test]
    fn project_queries_carry_no_issue_fields() {
        // Membership comes from the project's side; nothing here may grow
        // into a per-issue connection or reach the issue list's queries.
        for q in [PROJECTS_QUERY, PROJECT_ITEMS_QUERY] {
            assert!(!q.contains("labels"), "{q}");
            assert!(!q.contains("assignees"), "{q}");
        }
        assert!(PROJECT_ITEMS_QUERY.contains("items(first: 100"));
        assert!(PROJECTS_QUERY.contains("... on ProjectV2Owner"));
    }
}
