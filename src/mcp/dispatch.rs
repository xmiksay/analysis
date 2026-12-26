//! A tool call → the REST handler of the same operation, with extractors
//! built from the arguments: the result is exactly the REST response DTO and
//! the rules (roles, validation, merges, locks) are the routes' own.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use rmcp::ErrorData;
use rmcp::model::JsonObject;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::app::AppState;
use crate::attachments;
use crate::domain::{
    analyses, digests, feeds, news, pages, search, series, skills, sources, staleness, tags, topics,
};
use crate::error::AppError;
use crate::extract::{self, Body, Params, Rejected};
use crate::sharing;
use crate::sharing::routes::reader;
use crate::space::scope::{Need, SpaceScope};

/// Why a call failed: a domain error (a tool result with `isError`) or bad
/// arguments (a JSON-RPC error).
pub enum Failure {
    Tool(AppError),
    Protocol(ErrorData),
}

impl From<AppError> for Failure {
    fn from(e: AppError) -> Self {
        Self::Tool(e)
    }
}

impl From<Rejected> for Failure {
    fn from(r: Rejected) -> Self {
        match r {
            Rejected::Unknown(name) => Self::Tool(AppError::field(&name, "unknown")),
            Rejected::Malformed(e) => {
                Self::Protocol(ErrorData::invalid_params(e.to_string(), None))
            }
        }
    }
}

/// A successful call: its JSON, and the text content when it is not that
/// JSON alone.
pub struct Output {
    pub value: Value,
    pub text: Option<String>,
}

type Outcome = Result<Output, Failure>;

/// The arguments of one call (C0 controls dropped, like a REST body).
pub struct Args(JsonObject);

impl Args {
    pub fn new(raw: Option<JsonObject>) -> Self {
        match extract::stored(Value::Object(raw.unwrap_or_default())) {
            Value::Object(map) => Self(map),
            _ => Self(JsonObject::new()),
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }

    /// A required string argument, taken out of the rest.
    fn key(&mut self, name: &str) -> Result<String, Failure> {
        match self.0.remove(name) {
            Some(Value::String(s)) => Ok(s),
            _ => Err(Failure::Protocol(ErrorData::invalid_params(
                format!("`{name}` must be a string"),
                None,
            ))),
        }
    }

    /// An optional string argument, taken out of the rest.
    fn optional(&mut self, name: &str) -> Result<Option<String>, Failure> {
        match self.0.remove(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(Failure::Protocol(ErrorData::invalid_params(
                format!("`{name}` must be a string"),
                None,
            ))),
        }
    }

    /// The other arguments as the operation's body / query input.
    fn rest<T: DeserializeOwned>(&mut self) -> Result<T, Failure> {
        Ok(extract::from_value(Value::Object(std::mem::take(
            &mut self.0,
        )))?)
    }
}

/// A REST handler's successful response as JSON.
trait Reply {
    fn value(self) -> Result<Value, AppError>;
}

impl<T: Serialize> Reply for Json<T> {
    fn value(self) -> Result<Value, AppError> {
        serde_json::to_value(self.0).map_err(|e| AppError::Internal(e.into()))
    }
}

impl<T: Serialize> Reply for (StatusCode, Json<T>) {
    fn value(self) -> Result<Value, AppError> {
        self.1.value()
    }
}

/// A `204` (the removes).
impl Reply for StatusCode {
    fn value(self) -> Result<Value, AppError> {
        Ok(json!({"removed": true}))
    }
}

fn out(r: Result<impl Reply, AppError>) -> Outcome {
    Ok(Output {
        value: r?.value()?,
        text: None,
    })
}

/// Runs tool `name` (known and allowed: the caller checked) for `scope`.
pub async fn call(state: &AppState, scope: &SpaceScope, name: &str, mut a: Args) -> Outcome {
    let st = || State(state.clone());
    // The handlers' own extractor types check the role again.
    fn need<const MIN: u8>(scope: &SpaceScope) -> Result<Need<MIN>, AppError> {
        Need::checked(scope)
    }
    let s = scope;
    match name {
        "list_skills" => out(skills::routes::list(st(), need(s)?, Params(a.rest()?)).await),
        "get_skill" => out(skills::routes::get(st(), need(s)?, Path(a.key("slug")?)).await),
        "list_tags" => out(tags::routes::list(st(), need(s)?).await),
        "list_topics" => match a.optional("space")? {
            Some(sp) => out(reader::topics(st(), need(s)?, Path(sp)).await),
            None => out(topics::routes::list(st(), need(s)?).await),
        },
        "get_topic" => {
            let slug = a.key("slug")?;
            match a.optional("space")? {
                Some(sp) => out(reader::topic(st(), need(s)?, Path((sp, slug))).await),
                None => out(topics::routes::get(st(), need(s)?, Path(slug)).await),
            }
        }
        "get_overview_page" => {
            let (topic, slug) = (a.key("topic")?, a.key("slug")?);
            match a.optional("space")? {
                Some(sp) => out(reader::page(st(), need(s)?, Path((sp, topic, slug))).await),
                None => out(pages::routes::get_page(st(), need(s)?, Path((topic, slug))).await),
            }
        }
        "list_news" => match a.optional("space")? {
            Some(sp) => out(reader::news(st(), need(s)?, Path(sp), Params(a.rest()?)).await),
            None => out(news::routes::list(st(), need(s)?, Params(a.rest()?)).await),
        },
        "get_news" => {
            let id = a.key("id")?;
            match a.optional("space")? {
                Some(sp) => out(reader::news_item(st(), need(s)?, Path((sp, id))).await),
                None => out(news::routes::get(st(), need(s)?, Path(id)).await),
            }
        }
        "get_attachment" => {
            let id = Path(a.key("id")?);
            let mut window: attachments::window::MarkdownWindow = a.rest()?;
            window.limit.get_or_insert(attachments::window::MCP_LIMIT);
            out(attachments::routes::get_one(st(), need(s)?, id, Params(window)).await)
        }
        "list_analyses" => match a.optional("space")? {
            Some(sp) => out(reader::analyses(st(), need(s)?, Path(sp), Params(a.rest()?)).await),
            None => out(analyses::routes::list(st(), need(s)?, Params(a.rest()?)).await),
        },
        "get_analysis" => {
            let slug = a.key("slug")?;
            match a.optional("space")? {
                Some(sp) => out(reader::analysis(st(), need(s)?, Path((sp, slug))).await),
                None => out(analyses::routes::get(st(), need(s)?, Path(slug)).await),
            }
        }
        "list_digests" => match a.optional("space")? {
            Some(sp) => out(reader::digests(st(), need(s)?, Path(sp), Params(a.rest()?)).await),
            None => out(digests::routes::list(st(), need(s)?, Params(a.rest()?)).await),
        },
        "get_digest" => {
            let run = a.key("run")?;
            match a.optional("space")? {
                Some(sp) => out(reader::digest(st(), need(s)?, Path((sp, run))).await),
                None => out(digests::routes::get(st(), need(s)?, Path(run)).await),
            }
        }
        "list_followed_spaces" => out(sharing::routes::list_follows(st(), need(s)?).await),
        "search" => out(search::routes::get_search(st(), need(s)?, Params(a.rest()?)).await),
        "work_queue" => out(staleness::routes::get_work_queue(st(), need(s)?).await),
        "list_feeds" => out(feeds::routes::list(st(), need(s)?).await),
        "list_sources" => out(sources::routes::list(st(), need(s)?, Params(a.rest()?)).await),
        "get_source" => out(sources::routes::get(st(), need(s)?, Path(a.key("domain")?)).await),
        "list_series" => out(series::routes::list(st(), need(s)?, Params(a.rest()?)).await),
        "get_series" => out(series::routes::get(st(), need(s)?, Path(a.key("slug")?)).await),
        "get_points" => {
            let slug = Path(a.key("slug")?);
            out(series::routes::get_points(st(), need(s)?, slug, Params(a.rest()?)).await)
        }
        "query_series" => {
            let slug = Path(a.key("slug")?);
            out(series::routes::query(st(), need(s)?, slug, Params(a.rest()?)).await)
        }
        "series_snapshot" => {
            let Json(snap) = series::routes::snapshot(st(), need(s)?, Params(a.rest()?)).await?;
            let table = series::snapshot::markdown(&snap);
            let value = Json(snap).value()?;
            Ok(Output {
                text: Some(format!("{table}\n{value}")),
                value,
            })
        }

        "upsert_skill" => {
            let slug = Path(a.key("slug")?);
            out(skills::routes::put(st(), need(s)?, slug, Body(a.rest()?)).await)
        }
        "upsert_tag" => {
            let slug = Path(a.key("slug")?);
            out(tags::routes::put(st(), need(s)?, slug, Body(a.rest()?)).await)
        }
        "upsert_topic" => {
            let slug = Path(a.key("slug")?);
            out(topics::routes::put(st(), need(s)?, slug, Body(a.rest()?)).await)
        }
        "triage_news" => {
            let id = Path(a.key("id")?);
            out(news::routes::set_topics(st(), need(s)?, id, Body(a.rest()?)).await)
        }
        "upsert_news" => out(news::routes::put(st(), need(s)?, Body(a.rest()?)).await),
        "refetch_article" => out(news::routes::refetch(st(), need(s)?, Path(a.key("id")?)).await),
        "upsert_analysis" => {
            let slug = Path(a.key("slug")?);
            out(analyses::routes::put(st(), need(s)?, slug, Body(a.rest()?)).await)
        }
        "upsert_digest" => {
            let run = Path(a.key("run")?);
            out(digests::routes::put(st(), need(s)?, run, Body(a.rest()?)).await)
        }
        "upsert_overview_page" => {
            let path = Path((a.key("topic")?, a.key("slug")?));
            out(pages::routes::put_page(st(), need(s)?, path, Body(a.rest()?)).await)
        }
        "upsert_review" => {
            let topic = Path(a.key("topic")?);
            out(pages::routes::put_review(st(), need(s)?, topic, Body(a.rest()?)).await)
        }
        "upsert_feed" => out(feeds::routes::put(st(), need(s)?, Body(a.rest()?)).await),
        "set_source" => {
            let domain = Path(a.key("domain")?);
            out(sources::routes::put(st(), need(s)?, domain, Body(a.rest()?)).await)
        }
        "refetch_source_articles" => {
            out(sources::routes::refetch(st(), need(s)?, Path(a.key("domain")?)).await)
        }
        "upsert_series" => {
            let slug = Path(a.key("slug")?);
            out(series::routes::put(st(), need(s)?, slug, Body(a.rest()?)).await)
        }
        "write_points" => {
            let slug = Path(a.key("slug")?);
            out(series::routes::write_points(st(), need(s)?, slug, Body(a.rest()?)).await)
        }
        "sync_series" => {
            let slug = Path(a.key("slug")?);
            out(series::routes::sync(st(), need(s)?, slug, Body(a.rest()?)).await)
        }

        "remove_tag" => out(tags::routes::delete(st(), need(s)?, Path(a.key("slug")?)).await),
        "remove_topic" => out(topics::routes::delete(st(), need(s)?, Path(a.key("slug")?)).await),
        "remove_analysis" => {
            out(analyses::routes::delete(st(), need(s)?, Path(a.key("slug")?)).await)
        }
        "remove_overview_page" => {
            let path = Path((a.key("topic")?, a.key("slug")?));
            out(pages::routes::delete_page(st(), need(s)?, path).await)
        }
        "remove_feed" => {
            let editor = need(s)?;
            let url = a.key("url")?;
            let f = feeds::service::find_by_url(&state.db, s.space_id, &url).await?;
            out(feeds::routes::delete(st(), editor, Path(f.id.to_string())).await)
        }
        "remove_series" => out(series::routes::delete(st(), need(s)?, Path(a.key("slug")?)).await),
        "delete_points" => {
            let slug = Path(a.key("slug")?);
            out(series::routes::delete_points(st(), need(s)?, slug, Params(a.rest()?)).await)
        }
        "remove_source" => {
            out(sources::routes::delete(st(), need(s)?, Path(a.key("domain")?)).await)
        }
        _ => Err(Failure::Protocol(super::unknown_tool())),
    }
}
