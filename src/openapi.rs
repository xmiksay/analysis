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
        crate::space::rename,
        crate::space::delete,
        crate::space::settings::get,
        crate::space::settings::set_oidc,
        crate::space::settings::set_smtp,
        crate::space::settings::clear_smtp,
        crate::space::settings::test_smtp,
        crate::space::settings::set_access,
        crate::space::members::list,
        crate::space::members::set_role,
        crate::space::members::remove,
        crate::space::invitations::list,
        crate::space::invitations::create,
        crate::space::invitations::revoke,
        crate::space::invitations::accept,
        crate::space::tokens::list,
        crate::space::tokens::create,
        crate::space::tokens::revoke,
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
}
