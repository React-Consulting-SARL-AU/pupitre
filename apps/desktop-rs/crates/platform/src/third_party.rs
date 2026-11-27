use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use ureq::Agent;

use crate::client::{agent, read_json, segment};

const CALL_TIMEOUT: Duration = Duration::from_secs(20);

const GITHUB_PER_PAGE: usize = 100;

/// Beyond five hundred repositories the person types the address instead.
const GITHUB_MAX_PAGES: usize = 5;

const INFISICAL_LOGIN: &str = "/api/v1/auth/universal-auth/login";

/// Marks the DNS records the app owns: the zone may carry names nobody here wrote.
pub const RECORD_COMMENT: &str = "pupitre";

/// The providers' public APIs; a test points them at a local server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub github: String,
    pub neon: String,
    pub vercel: String,
    pub supabase: String,
    pub stripe: String,
    pub cloudflare: String,
}

impl Endpoints {
    pub fn public() -> Self {
        Self {
            github: "https://api.github.com".to_owned(),
            neon: "https://console.neon.tech/api/v2".to_owned(),
            vercel: "https://api.vercel.com".to_owned(),
            supabase: "https://api.supabase.com".to_owned(),
            stripe: "https://api.stripe.com".to_owned(),
            cloudflare: "https://api.cloudflare.com/client/v4".to_owned(),
        }
    }
}

/// Carries the provider's own message, never the token nor a stack.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ProviderError {
    pub message: String,
    pub status: Option<u16>,
    /// A refusal the screens word themselves, when the provider's message would mislead.
    pub refusal: Option<&'static str>,
}

impl ProviderError {
    fn said(message: impl Into<String>, status: Option<u16>) -> Self {
        Self {
            message: message.into(),
            status,
            refusal: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionAccount {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionCheck {
    /// A provider with nothing to ask, such as a 1Password service account token.
    Unaskable,
    Answered(ConnectionAccount),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    #[error("the {kind} token was refused: {error}")]
    Revoked { kind: String, error: ProviderError },
    #[error("the {kind} token no longer opens the account {account}")]
    AccountGone { kind: String, account: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubRepo {
    pub full_name: String,
    pub name: String,
    pub owner: String,
    pub private: bool,
    pub default_branch: String,
    /// Empty for a repository that has never been pushed to.
    pub pushed_at: String,
    pub clone_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudflareZone {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsRecord {
    pub id: String,
    pub content: String,
    pub comment: Option<String>,
}

/// GitHub ids are numbers; the other providers use strings.
fn text(value: &Value) -> String {
    match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => String::new(),
    }
}

fn first_filled(values: &[String]) -> Option<String> {
    values.iter().find(|value| !value.is_empty()).cloned()
}

struct Http {
    agent: Agent,
}

impl Http {
    fn new() -> Self {
        Self {
            agent: agent(CALL_TIMEOUT),
        }
    }

    fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Option<&Value>,
    ) -> Result<(u16, Option<Value>), ProviderError> {
        let mut request = ureq::http::Request::builder().method(method).uri(url);

        for (name, value) in headers {
            request = request.header(*name, value);
        }

        let mut response = match body {
            Some(body) => self.run(
                request
                    .header("content-type", "application/json")
                    .body(body.to_string()),
            ),
            None => self.run(request.body(())),
        }?;

        Ok((response.status().as_u16(), read_json(response.body_mut())))
    }

    fn run<B: ureq::AsSendBody>(
        &self,
        request: Result<ureq::http::Request<B>, ureq::http::Error>,
    ) -> Result<ureq::http::Response<ureq::Body>, ProviderError> {
        let unsent = |error: String| ProviderError::said(error, None);
        let request = request.map_err(|error| unsent(error.to_string()))?;

        self.agent
            .run(request)
            .map_err(|error| unsent(error.to_string()))
    }

    /// A bearer read; a refusal carries the provider's `message`, or `error.message`.
    fn read(&self, url: &str, token: &str, accept: &str) -> Result<Value, ProviderError> {
        let headers = [
            ("accept", accept.to_owned()),
            ("authorization", format!("Bearer {token}")),
        ];
        let (status, body) = self.send("GET", url, &headers, None)?;

        match body {
            Some(body) if (200..300).contains(&status) => Ok(body),
            body => {
                let body = body.unwrap_or_default();
                let said = [text(&body["message"]), text(&body["error"]["message"])];

                Err(ProviderError::said(
                    first_filled(&said).unwrap_or_else(|| format!("HTTP {status}")),
                    Some(status),
                ))
            }
        }
    }
}

fn github_account(
    http: &Http,
    endpoints: &Endpoints,
    token: &str,
) -> Result<ConnectionAccount, ProviderError> {
    let body = http.read(
        &format!("{}/user", endpoints.github),
        token,
        "application/json",
    )?;
    let login = text(&body["login"]);

    if login.is_empty() {
        return Err(ProviderError::said("no login", None));
    }

    Ok(ConnectionAccount {
        id: first_filled(&[text(&body["id"])]).unwrap_or_else(|| login.clone()),
        name: login,
    })
}

fn named_account(
    id: String,
    names: &[String],
    missing: &str,
) -> Result<ConnectionAccount, ProviderError> {
    if id.is_empty() {
        return Err(ProviderError::said(missing, None));
    }

    Ok(ConnectionAccount {
        name: first_filled(names).unwrap_or_else(|| id.clone()),
        id,
    })
}

/// The token is the client secret; logging in is the only question a machine identity answers.
fn infisical_account(
    http: &Http,
    client_secret: &str,
    settings: &BTreeMap<String, String>,
) -> Result<ConnectionAccount, ProviderError> {
    let client_id = settings.get("client_id").cloned().unwrap_or_default();
    let domain = settings.get("domain").cloned().unwrap_or_default();
    let body = json!({ "clientId": client_id, "clientSecret": client_secret });
    let (status, answer) = http.send(
        "POST",
        &format!("{domain}{INFISICAL_LOGIN}"),
        &[("accept", "application/json".to_owned())],
        Some(&body),
    )?;
    let answer = answer.unwrap_or_default();
    let access = text(&answer["accessToken"]);

    if !(200..300).contains(&status) || access.is_empty() {
        return Err(ProviderError::said(
            first_filled(&[text(&answer["message"])]).unwrap_or_else(|| format!("HTTP {status}")),
            Some(status),
        ));
    }

    let claims: Value = access
        .split('.')
        .nth(1)
        .and_then(|payload| URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();

    Ok(ConnectionAccount {
        id: first_filled(&[text(&claims["identityId"])]).unwrap_or_else(|| client_id.clone()),
        name: first_filled(&[text(&claims["identityName"])]).unwrap_or(client_id),
    })
}

/// The token never appears in an error: only Cloudflare's own message surfaces.
pub fn verify_cloudflare_token(
    endpoints: &Endpoints,
    token: &str,
) -> Result<Vec<ConnectionAccount>, ProviderError> {
    let http = Http::new();
    let headers = [("authorization", format!("Bearer {token}"))];
    let (status, answer) = http.send(
        "GET",
        &format!("{}/accounts", endpoints.cloudflare),
        &headers,
        None,
    )?;

    cloudflare_result(status, answer).map(|result| {
        result
            .as_array()
            .map(|accounts| {
                accounts
                    .iter()
                    .map(|account| ConnectionAccount {
                        id: text(&account["id"]),
                        name: first_filled(&[text(&account["name"])])
                            .unwrap_or_else(|| text(&account["id"])),
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn cloudflare_result(status: u16, answer: Option<Value>) -> Result<Value, ProviderError> {
    let answer = answer.unwrap_or_default();

    if (200..300).contains(&status) && answer["success"] == Value::Bool(true) {
        return Ok(answer["result"].clone());
    }

    Err(ProviderError::said(
        first_filled(&[text(&answer["errors"][0]["message"])])
            .unwrap_or_else(|| format!("HTTP {status}")),
        Some(status),
    ))
}

/// `None` for a provider with nothing to ask; `settings` are those the token was given with.
pub fn accounts_of_token(
    endpoints: &Endpoints,
    kind: &str,
    token: &str,
    settings: &BTreeMap<String, String>,
) -> Result<Option<Vec<ConnectionAccount>>, ProviderError> {
    let http = Http::new();
    let json = "application/json";

    let single = match kind {
        "cloudflare" | "wrangler" => {
            let accounts = verify_cloudflare_token(endpoints, token)?;

            // A valid token lists no account unless it may read account settings.
            if accounts.is_empty() {
                return Err(ProviderError {
                    message: "no account".to_owned(),
                    status: None,
                    refusal: Some("refusal.connection.cloudflare.unlisted"),
                });
            }

            return Ok(Some(accounts));
        }
        "github" => github_account(&http, endpoints, token)?,
        "neon" => {
            let body = http.read(&format!("{}/users/me", endpoints.neon), token, json)?;
            named_account(
                text(&body["id"]),
                &[text(&body["name"]), text(&body["email"])],
                "no user",
            )?
        }
        "vercel" => {
            let body = http.read(&format!("{}/v2/user", endpoints.vercel), token, json)?;
            let user = &body["user"];
            named_account(
                text(&user["id"]),
                &[text(&user["username"]), text(&user["email"])],
                "no user",
            )?
        }
        "supabase" => {
            let body = http.read(&format!("{}/v1/profile", endpoints.supabase), token, json)?;
            named_account(
                text(&body["gotrue_id"]),
                &[text(&body["username"]), text(&body["primary_email"])],
                "no profile",
            )?
        }
        "stripe" => {
            let body = http.read(&format!("{}/v1/account", endpoints.stripe), token, json)?;
            named_account(
                text(&body["id"]),
                &[
                    text(&body["settings"]["dashboard"]["display_name"]),
                    text(&body["business_profile"]["name"]),
                ],
                "no account",
            )?
        }
        "infisical" => infisical_account(&http, token, settings)?,
        _ => return Ok(None),
    };

    Ok(Some(vec![single]))
}

pub fn chosen_account<'a>(
    accounts: &'a [ConnectionAccount],
    wanted: Option<&str>,
) -> Option<&'a ConnectionAccount> {
    match wanted {
        Some(wanted) => accounts.iter().find(|one| one.id == wanted),
        None if accounts.len() == 1 => accounts.first(),
        None => None,
    }
}

/// A working token that no longer opens its connected account is refused: the app reads that account's data.
pub fn check_token(
    endpoints: &Endpoints,
    kind: &str,
    token: &str,
    held: Option<&str>,
    settings: &BTreeMap<String, String>,
) -> Result<ConnectionCheck, CheckError> {
    let accounts = accounts_of_token(endpoints, kind, token, settings).map_err(|error| {
        CheckError::Revoked {
            kind: kind.to_owned(),
            error,
        }
    })?;

    let Some(accounts) = accounts else {
        return Ok(ConnectionCheck::Unaskable);
    };

    let account = chosen_account(&accounts, held).or_else(|| accounts.first());

    match account {
        Some(account) if held.is_none_or(|held| account.id == held) => {
            Ok(ConnectionCheck::Answered(account.clone()))
        }
        _ => Err(CheckError::AccountGone {
            kind: kind.to_owned(),
            account: held.unwrap_or_default().to_owned(),
        }),
    }
}

fn repo_of(row: &Value) -> Option<GithubRepo> {
    let full_name = text(&row["full_name"]);
    let clone_url = text(&row["clone_url"]);

    if full_name.is_empty() || clone_url.is_empty() {
        return None;
    }

    let owner = first_filled(&[
        text(&row["owner"]["login"]),
        full_name.split('/').next().unwrap_or_default().to_owned(),
    ])
    .unwrap_or_default();

    Some(GithubRepo {
        name: first_filled(&[text(&row["name"])]).unwrap_or_else(|| full_name.clone()),
        owner,
        private: row["private"] == Value::Bool(true),
        default_branch: text(&row["default_branch"]),
        pushed_at: first_filled(&[text(&row["pushed_at"]), text(&row["updated_at"])])
            .unwrap_or_default(),
        clone_url,
        full_name,
    })
}

/// Without `affiliation` GitHub lists only owned repositories, leaving out the organisation's.
pub fn github_repos(endpoints: &Endpoints, token: &str) -> Result<Vec<GithubRepo>, ProviderError> {
    let http = Http::new();
    let mut found = Vec::new();

    for page in 1..=GITHUB_MAX_PAGES {
        let url = format!(
            "{}/user/repos?affiliation=owner,collaborator,organization_member&sort=pushed&direction=desc&per_page={GITHUB_PER_PAGE}&page={page}",
            endpoints.github
        );
        let headers = [
            ("accept", "application/vnd.github+json".to_owned()),
            ("authorization", format!("Bearer {token}")),
            ("x-github-api-version", "2022-11-28".to_owned()),
        ];
        let (status, body) = http.send("GET", &url, &headers, None)?;
        let body = body.unwrap_or_default();

        if !(200..300).contains(&status) {
            return Err(ProviderError::said(
                first_filled(&[text(&body["message"])]).unwrap_or_else(|| format!("HTTP {status}")),
                Some(status),
            ));
        }

        let rows = body.as_array().cloned().unwrap_or_default();

        found.extend(rows.iter().filter_map(repo_of));

        if rows.len() < GITHUB_PER_PAGE {
            break;
        }
    }

    Ok(found)
}

/// The tunnels and DNS records of one Cloudflare account.
pub struct CloudflareApi {
    base: String,
    token: String,
    account: String,
    http: Http,
}

impl CloudflareApi {
    pub fn new(endpoints: &Endpoints, token: &str, account_id: &str) -> Self {
        Self {
            base: endpoints.cloudflare.clone(),
            token: token.to_owned(),
            account: segment(account_id),
            http: Http::new(),
        }
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, ProviderError> {
        let headers = [("authorization", format!("Bearer {}", self.token))];
        let (status, answer) =
            self.http
                .send(method, &format!("{}{path}", self.base), &headers, body)?;

        cloudflare_result(status, answer)
    }

    pub fn zones(&self) -> Result<Vec<CloudflareZone>, ProviderError> {
        let found = self.call(
            "GET",
            &format!("/zones?account.id={}&per_page=50", self.account),
            None,
        )?;

        Ok(found
            .as_array()
            .map(|zones| {
                zones
                    .iter()
                    .map(|zone| CloudflareZone {
                        id: text(&zone["id"]),
                        name: text(&zone["name"]),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// The longest match wins: an account may hold both a zone and one of its subdomains as zones.
    pub fn zone_of(&self, domain: &str) -> Result<Option<CloudflareZone>, ProviderError> {
        let wanted = domain.trim().to_lowercase();

        Ok(self
            .zones()?
            .into_iter()
            .filter(|zone| wanted == zone.name || wanted.ends_with(&format!(".{}", zone.name)))
            .max_by_key(|zone| zone.name.len()))
    }

    pub fn create_tunnel(&self, name: &str, secret: &str) -> Result<String, ProviderError> {
        let body = json!({ "name": name, "tunnel_secret": secret, "config_src": "local" });
        let created = self.call(
            "POST",
            &format!("/accounts/{}/cfd_tunnel", self.account),
            Some(&body),
        )?;

        Ok(text(&created["id"]))
    }

    /// A deleted tunnel still answers, carrying `deleted_at`.
    pub fn has_tunnel(&self, id: &str) -> Result<bool, ProviderError> {
        match self.call(
            "GET",
            &format!("/accounts/{}/cfd_tunnel/{}", self.account, segment(id)),
            None,
        ) {
            Ok(found) => Ok(found["deleted_at"].is_null()),
            Err(error) if error.status == Some(404) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// The API's name filter misses tunnels that still hold the name, so the whole list is matched here.
    pub fn find_tunnel(&self, name: &str) -> Result<Option<String>, ProviderError> {
        let found = self.call(
            "GET",
            &format!(
                "/accounts/{}/cfd_tunnel?is_deleted=false&per_page=1000",
                self.account
            ),
            None,
        )?;

        Ok(found
            .as_array()
            .and_then(|tunnels| tunnels.iter().find(|tunnel| tunnel["name"] == name))
            .map(|tunnel| text(&tunnel["id"])))
    }

    /// Without `cascade`, a tunnel still connected from a vanished machine refuses deletion.
    pub fn delete_tunnel(&self, id: &str) -> Result<(), ProviderError> {
        self.call(
            "DELETE",
            &format!(
                "/accounts/{}/cfd_tunnel/{}?cascade=true",
                self.account,
                segment(id)
            ),
            None,
        )
        .map(drop)
    }

    pub fn find_record(
        &self,
        zone_id: &str,
        fqdn: &str,
    ) -> Result<Option<DnsRecord>, ProviderError> {
        let found = self.call(
            "GET",
            &format!(
                "/zones/{}/dns_records?name={}",
                segment(zone_id),
                segment(fqdn)
            ),
            None,
        )?;

        Ok(found
            .as_array()
            .and_then(|records| records.first())
            .map(|record| DnsRecord {
                id: text(&record["id"]),
                content: text(&record["content"]),
                comment: record["comment"].as_str().map(str::to_owned),
            }))
    }

    pub fn create_record(
        &self,
        zone_id: &str,
        fqdn: &str,
        content: &str,
    ) -> Result<(), ProviderError> {
        let body = json!({ "type": "CNAME", "name": fqdn, "content": content, "proxied": true, "comment": RECORD_COMMENT });

        self.call(
            "POST",
            &format!("/zones/{}/dns_records", segment(zone_id)),
            Some(&body),
        )
        .map(drop)
    }

    pub fn update_record(
        &self,
        zone_id: &str,
        id: &str,
        content: &str,
    ) -> Result<(), ProviderError> {
        let body = json!({ "content": content, "proxied": true, "comment": RECORD_COMMENT });

        self.call(
            "PATCH",
            &format!("/zones/{}/dns_records/{}", segment(zone_id), segment(id)),
            Some(&body),
        )
        .map(drop)
    }

    pub fn delete_record(&self, zone_id: &str, id: &str) -> Result<(), ProviderError> {
        self.call(
            "DELETE",
            &format!("/zones/{}/dns_records/{}", segment(zone_id), segment(id)),
            None,
        )
        .map(drop)
    }
}
