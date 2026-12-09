//! Client for the Wayback Machine CDX search API.

use std::sync::Arc;

use tracing::warn;
use url::Url;

use crate::file_list::Snapshot;
use crate::http::HttpClient;
use crate::{Error, Result};

/// Public Wayback Machine host.
pub const DEFAULT_ARCHIVE_URL: &str = "https://web.archive.org";
/// CDX search endpoint below the archive host.
const CDX_PATH: &str = "cdx/search/cdx";
/// Header row the API sends first in JSON output.
const HEADER_ROW: [&str; 2] = ["timestamp", "original"];
/// Columns requested from the API, in [`HEADER_ROW`] order.
const FIELDS: &str = "timestamp,original";
/// Skip consecutive captures with identical content.
const COLLAPSE: &str = "digest";
/// Status filter applied unless `--all` is given.
const ONLY_SUCCESS: &str = "statuscode:200";

/// Which captures to ask for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CdxQuery {
    /// Include redirects and errors, not only `200` responses (`--all`).
    pub include_errors: bool,
    /// Earliest capture timestamp (`--from`).
    pub from: Option<u64>,
    /// Latest capture timestamp (`--to`).
    pub to: Option<u64>,
}

/// How far to look beyond the exact URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CdxScope {
    /// Only the URL itself, not everything below it (`--exact-url`).
    pub exact_url: bool,
    /// Maximum number of index pages to request (`--maximum-snapshot`).
    pub max_pages: u32,
}

/// Builds the query string pairs for one CDX request.
#[must_use]
pub fn query_params(url: &str, query: &CdxQuery, page: Option<u32>) -> Vec<(&'static str, String)> {
    let mut params = vec![
        ("output", "json".to_owned()),
        ("url", url.to_owned()),
        ("fl", FIELDS.to_owned()),
        ("collapse", COLLAPSE.to_owned()),
        ("gzip", "false".to_owned()),
    ];
    if !query.include_errors {
        params.push(("filter", ONLY_SUCCESS.to_owned()));
    }
    params.extend(query.from.map(|from| ("from", from.to_string())));
    params.extend(query.to.map(|to| ("to", to.to_string())));
    params.extend(page.map(|page| ("page", page.to_string())));
    params
}

/// Parses a JSON CDX body into snapshots, dropping the header row.
///
/// An empty body means no captures.
///
/// # Errors
/// Returns the JSON error when the body is not a table of strings.
pub fn parse_rows(body: &str) -> std::result::Result<Vec<Snapshot>, serde_json::Error> {
    if body.trim().is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<Vec<String>> = serde_json::from_str(body)?;
    Ok(rows.into_iter().filter_map(snapshot_from_row).collect())
}

fn snapshot_from_row(mut row: Vec<String>) -> Option<Snapshot> {
    if row.as_slice() == HEADER_ROW {
        return None;
    }
    let original = row.get_mut(1).map(std::mem::take)?;
    let timestamp = row.into_iter().next()?;
    Some(Snapshot {
        timestamp,
        original,
    })
}

/// Fetches snapshot lists from the CDX API.
#[derive(Debug, Clone)]
pub struct CdxClient {
    http: Arc<HttpClient>,
    endpoint: Url,
}

impl CdxClient {
    /// Creates a client for the archive at `archive_url`.
    ///
    /// # Errors
    /// Returns [`Error::InvalidUrl`] when the endpoint cannot be derived.
    pub fn new(http: Arc<HttpClient>, archive_url: &Url) -> Result<Self> {
        let base = format!("{}/{CDX_PATH}", archive_url.as_str().trim_end_matches('/'));
        Ok(Self {
            http,
            endpoint: Error::parse_url(&base)?,
        })
    }

    /// Fetches one page; `None` asks for the unpaged, freshest index.
    ///
    /// # Errors
    /// Returns an error on network failure, a non success status, or a body
    /// that is not a CDX table.
    pub async fn fetch_page(
        &self,
        url: &str,
        query: &CdxQuery,
        page: Option<u32>,
    ) -> Result<Vec<Snapshot>> {
        let mut request_url = self.endpoint.clone();
        request_url
            .query_pairs_mut()
            .extend_pairs(query_params(url, query, page));
        let body = self
            .http
            .with_body_retries(&request_url, || self.fetch_body(&request_url))
            .await?;
        parse_rows(&body).map_err(|source| Error::InvalidIndex {
            url: request_url.into(),
            source,
        })
    }

    async fn fetch_body(&self, url: &Url) -> Result<String> {
        let response = self.http.get(url).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(Error::Status {
                url: url.to_string(),
                status: status.as_u16(),
            });
        }
        response
            .text()
            .await
            .map_err(|source| Error::body(url, source))
    }

    /// Fetches every snapshot for `url`, calling `on_page` after each page.
    ///
    /// Without `exact_url`, also pages through `url/*` until an empty page,
    /// a failing page, or `max_pages` is reached. A failing wildcard page is
    /// logged and ends paging, keeping what was already fetched.
    ///
    /// # Errors
    /// Returns an error only when the request for `url` itself fails.
    pub async fn fetch_all(
        &self,
        url: &str,
        scope: CdxScope,
        query: &CdxQuery,
        on_page: &mut dyn FnMut(),
    ) -> Result<Vec<Snapshot>> {
        let mut snapshots = self.fetch_page(url, query, None).await?;
        on_page();
        if !scope.exact_url {
            self.fetch_wildcard_pages(url, scope.max_pages, query, on_page, &mut snapshots)
                .await;
        }
        Ok(snapshots)
    }

    async fn fetch_wildcard_pages(
        &self,
        url: &str,
        max_pages: u32,
        query: &CdxQuery,
        on_page: &mut dyn FnMut(),
        snapshots: &mut Vec<Snapshot>,
    ) {
        let wildcard = format!("{url}/*");
        for page in 0..max_pages {
            match self.fetch_page(&wildcard, query, Some(page)).await {
                Ok(batch) if batch.is_empty() => break,
                Ok(batch) => snapshots.extend(batch),
                Err(error) => return warn_incomplete(page, &error),
            }
            on_page();
        }
    }
}

fn warn_incomplete(page: u32, error: &Error) {
    warn!("stopped at index page {page}, results may be incomplete: {error}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value<'a>(params: &'a [(&str, String)], key: &str) -> Option<&'a str> {
        params
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn default_query_filters_to_status_200() {
        let params = query_params("a.com", &CdxQuery::default(), None);
        assert_eq!(value(&params, "filter"), Some("statuscode:200"));
        assert_eq!(value(&params, "url"), Some("a.com"));
        assert_eq!(value(&params, "page"), None);
    }

    #[test]
    fn include_errors_drops_status_filter() {
        let query = CdxQuery {
            include_errors: true,
            ..CdxQuery::default()
        };
        assert_eq!(value(&query_params("a.com", &query, None), "filter"), None);
    }

    #[test]
    fn from_to_and_page_are_added() {
        let query = CdxQuery {
            from: Some(2005),
            to: Some(2010),
            ..CdxQuery::default()
        };
        let params = query_params("a.com", &query, Some(3));
        assert_eq!(value(&params, "from"), Some("2005"));
        assert_eq!(value(&params, "to"), Some("2010"));
        assert_eq!(value(&params, "page"), Some("3"));
    }

    #[test]
    fn header_row_is_dropped() {
        let rows =
            parse_rows(r#"[["timestamp","original"],["2005","http://a.com/"]]"#).expect("valid");
        assert_eq!(
            rows,
            [Snapshot {
                timestamp: "2005".into(),
                original: "http://a.com/".into()
            }]
        );
    }

    #[test]
    fn empty_body_has_no_rows() {
        assert!(parse_rows("").expect("valid").is_empty());
    }

    #[test]
    fn invalid_json_is_an_error() {
        assert!(parse_rows("<html>oops</html>").is_err());
    }

    #[test]
    fn short_rows_are_skipped() {
        assert!(parse_rows(r#"[["2005"]]"#).expect("valid").is_empty());
    }
}
