mod common;

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{Answer, FakePlatform, Seen};
use pupitre_platform::{
    CheckError, CloudflareApi, ConnectionAccount, ConnectionCheck, Endpoints, accounts_of_token,
    check_token, chosen_account, github_repos,
};
use serde_json::{Value, json};

const TOKEN: &str = "tok-secret-1234";

fn endpoints(url: &str) -> Endpoints {
    Endpoints {
        github: url.to_owned(),
        neon: url.to_owned(),
        vercel: url.to_owned(),
        supabase: url.to_owned(),
        stripe: url.to_owned(),
        cloudflare: url.to_owned(),
    }
}

fn account(id: &str, name: &str) -> ConnectionAccount {
    ConnectionAccount {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

fn answering(routes: Vec<(&'static str, u16, Value)>) -> FakePlatform {
    FakePlatform::start(move |request: &Seen| {
        let path = request.path.split('?').next().unwrap_or_default();

        routes
            .iter()
            .find(|(route, _, _)| *route == path)
            .map_or_else(
                || Answer::json(404, "{}"),
                |(_, status, body)| Answer::json(*status, &body.to_string()),
            )
    })
}

fn names(kind: &str, platform: &FakePlatform) -> Result<Option<Vec<ConnectionAccount>>, String> {
    accounts_of_token(&endpoints(&platform.url), kind, TOKEN, &BTreeMap::new())
        .map_err(|error| error.message)
}

#[test]
fn each_provider_names_its_account_as_its_dashboard_does() {
    let platform = answering(vec![
        ("/user", 200, json!({ "id": 42, "login": "ada" })),
        (
            "/users/me",
            200,
            json!({ "id": "neon-1", "name": "", "email": "ada@acme.test" }),
        ),
        (
            "/v2/user",
            200,
            json!({ "user": { "id": "v-1", "username": "ada-v" } }),
        ),
        (
            "/v1/profile",
            200,
            json!({ "gotrue_id": "s-1", "primary_email": "ada@s.test" }),
        ),
        (
            "/v1/account",
            200,
            json!({ "id": "acct_1", "settings": { "dashboard": { "display_name": "Acme" } } }),
        ),
    ]);

    assert_eq!(
        names("github", &platform),
        Ok(Some(vec![account("42", "ada")]))
    );
    assert_eq!(
        names("neon", &platform),
        Ok(Some(vec![account("neon-1", "ada@acme.test")]))
    );
    assert_eq!(
        names("vercel", &platform),
        Ok(Some(vec![account("v-1", "ada-v")]))
    );
    assert_eq!(
        names("supabase", &platform),
        Ok(Some(vec![account("s-1", "ada@s.test")]))
    );
    assert_eq!(
        names("stripe", &platform),
        Ok(Some(vec![account("acct_1", "Acme")]))
    );
    assert_eq!(names("onepassword", &platform), Ok(None));
    assert!(
        platform
            .seen()
            .iter()
            .all(|seen| seen.authorization.as_deref() == Some("Bearer tok-secret-1234"))
    );
}

#[test]
fn a_refusal_carries_the_provider_s_words_never_the_token() {
    let platform = answering(vec![
        (
            "/v1/account",
            401,
            json!({ "error": { "message": "Invalid API Key provided" } }),
        ),
        ("/user", 401, json!({ "message": "Bad credentials" })),
        ("/v2/user", 500, json!({})),
    ]);

    assert_eq!(
        names("stripe", &platform),
        Err("Invalid API Key provided".to_owned())
    );
    assert_eq!(
        names("github", &platform),
        Err("Bad credentials".to_owned())
    );
    assert_eq!(names("vercel", &platform), Err("HTTP 500".to_owned()));
}

#[test]
fn cloudflare_lists_every_account_and_names_a_token_that_may_read_none() {
    let listing = answering(vec![(
        "/accounts",
        200,
        json!({ "success": true, "result": [{ "id": "c-1", "name": "Acme" }, { "id": "c-2", "name": "" }] }),
    )]);
    let empty = answering(vec![(
        "/accounts",
        200,
        json!({ "success": true, "result": [] }),
    )]);

    assert_eq!(
        names("cloudflare", &listing),
        Ok(Some(vec![account("c-1", "Acme"), account("c-2", "c-2")]))
    );
    assert_eq!(
        accounts_of_token(&endpoints(&empty.url), "wrangler", TOKEN, &BTreeMap::new())
            .map_err(|error| error.refusal),
        Err(Some("refusal.connection.cloudflare.unlisted"))
    );

    let accounts = [account("c-1", "Acme"), account("c-2", "c-2")];

    assert_eq!(chosen_account(&accounts, Some("c-2")), Some(&accounts[1]));
    assert_eq!(chosen_account(&accounts, None), None);
    assert_eq!(chosen_account(&accounts[..1], None), Some(&accounts[0]));
}

#[test]
fn a_check_weighs_the_connected_account_and_refuses_one_that_is_gone() {
    let platform = answering(vec![(
        "/accounts",
        200,
        json!({ "success": true, "result": [{ "id": "c-1", "name": "Acme" }, { "id": "c-2", "name": "Beta" }] }),
    )]);
    let urls = endpoints(&platform.url);
    let none = BTreeMap::new();

    assert_eq!(
        check_token(&urls, "cloudflare", TOKEN, Some("c-2"), &none),
        Ok(ConnectionCheck::Answered(account("c-2", "Beta")))
    );
    assert_eq!(
        check_token(&urls, "cloudflare", TOKEN, Some("c-9"), &none),
        Err(CheckError::AccountGone {
            kind: "cloudflare".to_owned(),
            account: "c-9".to_owned()
        })
    );
    assert_eq!(
        check_token(&urls, "onepassword", TOKEN, None, &none),
        Ok(ConnectionCheck::Unaskable)
    );
    assert!(matches!(
        check_token(&urls, "github", TOKEN, None, &none),
        Err(CheckError::Revoked { .. })
    ));
}

#[test]
fn an_infisical_identity_is_named_by_the_access_token_its_instance_hands_back() {
    let claims = URL_SAFE_NO_PAD
        .encode(json!({ "identityId": "id-7", "identityName": "ci-bot" }).to_string());
    let access = format!("header.{claims}.signature");
    let platform = answering(vec![(
        "/api/v1/auth/universal-auth/login",
        200,
        json!({ "accessToken": access }),
    )]);
    let refusing = answering(vec![(
        "/api/v1/auth/universal-auth/login",
        401,
        json!({ "message": "Invalid credentials" }),
    )]);
    let settings = |url: &str| {
        BTreeMap::from([
            ("client_id".to_owned(), "client-1".to_owned()),
            ("domain".to_owned(), url.to_owned()),
        ])
    };

    assert_eq!(
        accounts_of_token(
            &endpoints(&platform.url),
            "infisical",
            "secret",
            &settings(&platform.url)
        ),
        Ok(Some(vec![account("id-7", "ci-bot")]))
    );
    assert_eq!(
        accounts_of_token(
            &endpoints(&refusing.url),
            "infisical",
            "secret",
            &settings(&refusing.url)
        )
        .map_err(|error| error.message),
        Err("Invalid credentials".to_owned())
    );

    let sent: Value = platform
        .seen()
        .first()
        .map(|seen| serde_json::from_str(&seen.body).unwrap_or_default())
        .unwrap_or_default();

    assert_eq!(
        sent,
        json!({ "clientId": "client-1", "clientSecret": "secret" })
    );
}

#[test]
fn github_repositories_are_read_page_by_page_with_the_organisation_s() {
    let platform = answering(vec![(
        "/user/repos",
        200,
        json!([
            { "full_name": "acme/shop", "clone_url": "https://github.com/acme/shop.git", "name": "shop", "owner": { "login": "acme" }, "private": true, "default_branch": "main", "pushed_at": "2026-09-01T10:00:00Z" },
            { "full_name": "ada/notes", "clone_url": "https://github.com/ada/notes.git", "updated_at": "2026-08-01T10:00:00Z" },
            { "full_name": "", "clone_url": "" },
        ]),
    )]);
    let refusing = answering(vec![(
        "/user/repos",
        403,
        json!({ "message": "rate limited" }),
    )]);

    let repos =
        github_repos(&endpoints(&platform.url), TOKEN).unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(repos.len(), 2);
    assert!(repos[0].private);
    assert_eq!(repos[1].owner, "ada");
    assert_eq!(repos[1].name, "ada/notes");
    assert_eq!(repos[1].pushed_at, "2026-08-01T10:00:00Z");
    assert!(
        platform.seen()[0]
            .path
            .contains("affiliation=owner,collaborator,organization_member")
    );
    assert_eq!(
        github_repos(&endpoints(&refusing.url), TOKEN).map_err(|error| error.message),
        Err("rate limited".to_owned())
    );
}

#[test]
fn cloudflare_finds_the_longest_zone_and_tunnels_by_name() {
    let platform = answering(vec![
        (
            "/zones",
            200,
            json!({ "success": true, "result": [{ "id": "z-1", "name": "acme.test" }, { "id": "z-2", "name": "dev.acme.test" }] }),
        ),
        (
            "/accounts/acct/cfd_tunnel",
            200,
            json!({ "success": true, "result": [{ "id": "t-1", "name": "pupitre-vps" }] }),
        ),
        (
            "/accounts/acct/cfd_tunnel/t-1",
            200,
            json!({ "success": true, "result": { "deleted_at": "2026-09-01T10:00:00Z" } }),
        ),
        (
            "/accounts/acct/cfd_tunnel/t-2",
            404,
            json!({ "success": false, "errors": [{ "message": "not found" }] }),
        ),
    ]);
    let api = CloudflareApi::new(&endpoints(&platform.url), TOKEN, "acct");

    assert_eq!(
        api.zone_of("App.Dev.Acme.test")
            .map(|zone| zone.map(|zone| zone.id)),
        Ok(Some("z-2".to_owned()))
    );
    assert_eq!(
        api.zone_of("other.test").map(|zone| zone.is_none()),
        Ok(true)
    );
    assert_eq!(api.find_tunnel("pupitre-vps"), Ok(Some("t-1".to_owned())));
    assert_eq!(api.has_tunnel("t-1"), Ok(false));
    assert_eq!(api.has_tunnel("t-2"), Ok(false));
}
