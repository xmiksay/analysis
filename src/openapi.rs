//! OpenAPI document, served at `/api/openapi.json` and printed by
//! `analysis openapi` (the source of `frontend/src/api/schema.d.ts`).

use axum::Json;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    info(title = "Analysis API"),
    paths(
        crate::health::live,
        crate::health::health,
        crate::auth::routes::context,
        crate::auth::routes::me,
        crate::auth::routes::login,
        crate::auth::routes::callback,
        crate::auth::routes::logout,
        crate::space::routes::update,
        crate::space::routes::delete,
        crate::space::routes::manifest::get,
        crate::space::routes::settings::get,
        crate::space::routes::settings::set_oidc,
        crate::space::routes::settings::set_smtp,
        crate::space::routes::settings::clear_smtp,
        crate::space::routes::settings::test_smtp,
        crate::space::routes::settings::set_access,
        crate::space::routes::connector_keys::list,
        crate::space::routes::connector_keys::set,
        crate::space::routes::connector_keys::delete,
        crate::space::routes::members::list,
        crate::space::routes::members::set_role,
        crate::space::routes::members::remove,
        crate::space::routes::invitations::list,
        crate::space::routes::invitations::create,
        crate::space::routes::invitations::revoke,
        crate::space::routes::invitations::accept,
        crate::space::routes::tokens::list,
        crate::space::routes::tokens::create,
        crate::space::routes::tokens::revoke,
        crate::space::routes::feed_tokens::list,
        crate::space::routes::feed_tokens::create,
        crate::space::routes::feed_tokens::revoke,
        crate::domain::topics::routes::list,
        crate::domain::topics::routes::get,
        crate::domain::topics::routes::put,
        crate::domain::topics::routes::delete,
        crate::domain::sources::routes::list,
        crate::domain::sources::routes::get,
        crate::domain::sources::routes::put,
        crate::domain::sources::routes::delete,
        crate::domain::sources::routes::refetch,
        crate::domain::news::routes::put,
        crate::domain::news::routes::list,
        crate::domain::news::routes::get,
        crate::domain::news::routes::delete,
        crate::domain::news::routes::set_topics,
        crate::domain::news::routes::set_status,
        crate::domain::news::routes::refetch,
        crate::domain::feeds::routes::list,
        crate::domain::feeds::routes::put,
        crate::domain::feeds::routes::delete,
        crate::domain::feeds::routes::poll_now,
        crate::domain::analyses::routes::put,
        crate::domain::analyses::routes::get,
        crate::domain::analyses::routes::list,
        crate::domain::analyses::routes::delete,
        crate::domain::pages::routes::put_page,
        crate::domain::pages::routes::get_page,
        crate::domain::pages::routes::delete_page,
        crate::domain::pages::routes::page_versions,
        crate::domain::pages::routes::page_version,
        crate::domain::pages::routes::restore_page_version,
        crate::domain::pages::routes::put_review,
        crate::domain::pages::routes::get_review,
        crate::domain::pages::routes::review_versions,
        crate::domain::pages::routes::review_version,
        crate::domain::pages::routes::restore_review_version,
        crate::domain::tags::routes::list,
        crate::domain::tags::routes::put,
        crate::domain::tags::routes::delete,
        crate::domain::digests::routes::put,
        crate::domain::digests::routes::get,
        crate::domain::digests::routes::list,
        crate::domain::digests::routes::delete,
        crate::domain::skills::routes::list,
        crate::domain::skills::routes::get,
        crate::domain::skills::routes::put,
        crate::domain::skills::routes::delete,
        crate::domain::skills::routes::versions,
        crate::domain::skills::routes::version,
        crate::domain::skills::routes::restore,
        crate::domain::series::routes::list,
        crate::domain::series::routes::get,
        crate::domain::series::routes::put,
        crate::domain::series::routes::create,
        crate::domain::series::routes::link_topic,
        crate::domain::series::routes::unlink_topic,
        crate::domain::series::routes::delete,
        crate::domain::series::routes::get_points,
        crate::domain::series::routes::write_points,
        crate::domain::series::routes::delete_points,
        crate::domain::series::routes::query,
        crate::domain::series::routes::snapshot,
        crate::domain::series::routes::sync,
        crate::domain::staleness::routes::get_work_queue,
        crate::domain::search::routes::get_search,
        crate::media::routes::get,
        crate::attachments::routes::list,
        crate::attachments::routes::get_one,
        crate::attachments::routes::put,
        crate::attachments::routes::delete,
        crate::attachments::routes::from_url,
        crate::attachments::routes::upload::upload,
        crate::attachments::routes::file::get_file,
        crate::attachments::routes::file::get_figure,
        crate::shares::routes::list,
        crate::shares::routes::create,
        crate::shares::routes::get_one,
        crate::shares::routes::put,
        crate::shares::routes::delete,
        crate::shares::routes::refresh,
        crate::shares::routes::export_pdf,
        crate::render::routes::render,
        crate::sharing::routes::update,
        crate::sharing::routes::list_grants,
        crate::sharing::routes::create_grant,
        crate::sharing::routes::revoke_grant,
        crate::sharing::routes::list_offers,
        crate::sharing::routes::list_directory,
        crate::sharing::routes::list_followers,
        crate::sharing::routes::list_follows,
        crate::sharing::routes::follow,
        crate::sharing::routes::unfollow,
        crate::sharing::routes::directory,
        crate::sharing::routes::reader::topics,
        crate::sharing::routes::reader::topic,
        crate::sharing::routes::reader::page,
        crate::sharing::routes::reader::analyses,
        crate::sharing::routes::reader::analysis,
        crate::sharing::routes::reader::digests,
        crate::sharing::routes::reader::digest,
        crate::sharing::routes::reader::news,
        crate::sharing::routes::reader::news_item,
        crate::sharing::routes::reader::figure,
        crate::sharing::routes::reader::media,
    ),
    components(schemas(crate::error::ErrorBody))
)]
pub struct ApiDoc;

pub async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_probes_and_error_body() {
        let doc = ApiDoc::openapi();
        assert!(doc.paths.paths.contains_key("/api/health"));
        assert!(doc.paths.paths.contains_key("/api/live"));
        assert!(doc.paths.paths.contains_key("/api/context"));
        assert!(doc.paths.paths.contains_key("/api/members/{user_id}"));
        let schemas = doc.components.expect("components").schemas;
        assert!(schemas.contains_key("ErrorBody"));
        assert!(schemas.contains_key("HealthResponse"));
    }

    /// Duplicate ids make openapi-typescript merge operations: `schema.d.ts`
    /// would type one route with another's response.
    #[test]
    fn operation_ids_are_unique() {
        let doc = ApiDoc::openapi();
        let mut seen = std::collections::HashSet::new();
        for (path, item) in &doc.paths.paths {
            let ops = [&item.get, &item.put, &item.post, &item.delete, &item.patch];
            for op in ops.into_iter().flatten() {
                let id = op.operation_id.clone().unwrap_or_default();
                assert!(!id.is_empty(), "{path}: no operationId");
                assert!(
                    seen.insert(id.clone()),
                    "{path}: duplicate operationId {id}"
                );
            }
        }
    }

    /// The partial-write inputs (merge semantics): every field but a key is
    /// optional and nullable, so `schema.d.ts` types them `x?: T | null`.
    #[test]
    fn patch_inputs_are_optional_and_nullable() {
        let doc = serde_json::to_value(ApiDoc::openapi()).expect("json");
        let inputs = [
            ("TagInput", &[][..]),
            ("TopicInput", &[]),
            ("NewsInput", &["url"]),
            ("TriageInput", &[]),
            ("AnalysisInput", &[]),
            ("PageInput", &[]),
            ("ReviewInput", &[]),
            ("FeedInput", &["url"]),
            ("SourceInput", &[]),
            ("SkillInput", &[]),
            ("SpaceInput", &[]),
            ("AttachmentInput", &[]),
            ("ShareInput", &[]),
            ("SeriesInput", &[]),
            ("SharingInput", &[]),
            ("DigestInput", &[]),
        ];
        let null = serde_json::json!("null");
        for (name, keys) in inputs {
            let schema = &doc["components"]["schemas"][name];
            let required = schema["required"].as_array().cloned().unwrap_or_default();
            assert_eq!(required, keys.to_vec(), "{name}: required");
            let props = schema["properties"].as_object().expect(name);
            for (field, s) in props.iter().filter(|(f, _)| !keys.contains(&f.as_str())) {
                let typed = s["type"].as_array().is_some_and(|t| t.contains(&null));
                let one_of = s["oneOf"]
                    .as_array()
                    .is_some_and(|o| o.iter().any(|i| i["type"] == null));
                assert!(typed || one_of, "{name}.{field}: not nullable: {s}");
            }
        }
    }

    /// `IntoParams` defaults to `in: path`: a query struct without
    /// `parameter_in = Query` would type its filters as path params in `schema.d.ts`.
    #[test]
    fn path_params_appear_in_their_template() {
        use utoipa::openapi::path::ParameterIn;
        let doc = ApiDoc::openapi();
        let mut checked = 0;
        for (path, item) in &doc.paths.paths {
            let ops = [&item.get, &item.put, &item.post, &item.delete, &item.patch];
            for op in ops.into_iter().flatten() {
                for p in op.parameters.iter().flatten() {
                    if matches!(p.parameter_in, ParameterIn::Path) {
                        let placeholder = format!("{{{}}}", p.name);
                        assert!(
                            path.contains(&placeholder),
                            "{path}: `{}` is in: path but not in the template",
                            p.name
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 0, "no path params found: the walk is broken");
    }
}
