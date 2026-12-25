//! The phase 2 rows of the role table: members, invitations, API tokens and
//! the space settings (no API tokens except where noted).

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::{Route, Targets};
use analysis::space::role::Role;

pub fn routes() -> Vec<Route> {
    use Method as M;
    use StatusCode as S;
    let r = |method, template, path: fn(&Targets) -> String, body, min, allowed| Route {
        method,
        template,
        path,
        body,
        min,
        tokens: false,
        allowed,
    };
    vec![
        Route {
            tokens: true,
            ..r(
                M::GET,
                "/api/space/manifest",
                |_| "/api/space/manifest".into(),
                None,
                Role::Viewer,
                S::OK,
            )
        },
        Route {
            tokens: true,
            ..r(
                M::GET,
                "/api/members",
                |_| "/api/members".into(),
                None,
                Role::Viewer,
                S::OK,
            )
        },
        r(
            M::PUT,
            "/api/members/{user_id}",
            |t| format!("/api/members/{}", t.member),
            Some(json!({"role": "editor"})),
            Role::Admin,
            S::OK,
        ),
        r(
            M::DELETE,
            "/api/members/{user_id}",
            |t| format!("/api/members/{}", t.member),
            None,
            Role::Admin,
            S::NO_CONTENT,
        ),
        r(
            M::PUT,
            "/api/space",
            |_| "/api/space".into(),
            Some(json!({"name": "New", "mcp_remove_tools": true, "mcp_output_schemas": true})),
            Role::Admin,
            S::OK,
        ),
        // A wrong confirmation slug: allowed callers get past the role check to the 422.
        r(
            M::DELETE,
            "/api/space",
            |_| "/api/space".into(),
            Some(json!({"slug": "wrong"})),
            Role::Owner,
            S::UNPROCESSABLE_ENTITY,
        ),
        r(
            M::GET,
            "/api/invitations",
            |_| "/api/invitations".into(),
            None,
            Role::Admin,
            S::OK,
        ),
        r(
            M::POST,
            "/api/invitations",
            |_| "/api/invitations".into(),
            Some(json!({"email": "n@x.cz", "role": "viewer"})),
            Role::Admin,
            S::CREATED,
        ),
        r(
            M::DELETE,
            "/api/invitations/{id}",
            |t| format!("/api/invitations/{}", t.invitation),
            None,
            Role::Admin,
            S::NO_CONTENT,
        ),
        r(
            M::GET,
            "/api/tokens",
            |_| "/api/tokens".into(),
            None,
            Role::Admin,
            S::OK,
        ),
        r(
            M::POST,
            "/api/tokens",
            |_| "/api/tokens".into(),
            Some(json!({"name": "t", "role": "viewer"})),
            Role::Admin,
            S::CREATED,
        ),
        r(
            M::DELETE,
            "/api/tokens/{id}",
            |t| format!("/api/tokens/{}", t.token),
            None,
            Role::Admin,
            S::NO_CONTENT,
        ),
        r(
            M::GET,
            "/api/space/settings",
            |_| "/api/space/settings".into(),
            None,
            Role::Owner,
            S::OK,
        ),
        // An invalid issuer: allowed callers get past the role check to the 422.
        r(
            M::PUT,
            "/api/space/settings/oidc",
            |_| "/api/space/settings/oidc".into(),
            Some(json!({"issuer": "http://id.example.com", "client_id": "x"})),
            Role::Owner,
            S::UNPROCESSABLE_ENTITY,
        ),
        r(
            M::PUT,
            "/api/space/settings/smtp",
            |_| "/api/space/settings/smtp".into(),
            Some(json!({"url": "smtp://mail.example.com", "from": "a@x.cz"})),
            Role::Owner,
            S::OK,
        ),
        r(
            M::DELETE,
            "/api/space/settings/smtp",
            |_| "/api/space/settings/smtp".into(),
            None,
            Role::Owner,
            S::NO_CONTENT,
        ),
        // No SMTP configured: allowed callers reach the 422.
        r(
            M::POST,
            "/api/space/settings/smtp/test",
            |_| "/api/space/settings/smtp/test".into(),
            None,
            Role::Owner,
            S::UNPROCESSABLE_ENTITY,
        ),
        r(
            M::PUT,
            "/api/space/settings/access",
            |_| "/api/space/settings/access".into(),
            Some(json!({"mode": "open", "default_role": "viewer", "allowed_email_domains": []})),
            Role::Owner,
            S::OK,
        ),
        Route {
            tokens: true,
            ..r(
                M::GET,
                "/api/space/connector-keys",
                |_| "/api/space/connector-keys".into(),
                None,
                Role::Editor,
                S::OK,
            )
        },
        r(
            M::PUT,
            "/api/space/connector-keys/{provider}",
            |_| "/api/space/connector-keys/fred".into(),
            Some(json!({"key": "abcd1234"})),
            Role::Admin,
            S::OK,
        ),
        // No key stored: allowed callers get past the role check to the 404.
        r(
            M::DELETE,
            "/api/space/connector-keys/{provider}",
            |_| "/api/space/connector-keys/fred".into(),
            None,
            Role::Admin,
            S::NOT_FOUND,
        ),
    ]
}
