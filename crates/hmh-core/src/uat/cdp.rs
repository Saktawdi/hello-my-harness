//! Only sessions provisioned for an explicitly approved test origin are eligible.
//! Never enumerate, select or export an existing browser profile.
use super::{Engine, Kind, Repo, Vault, check_key, vault::totp};
use crate::{Code, Result, registry::hash};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    net::{SocketAddr, TcpStream},
    path::Path,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, client::client_with_config, protocol::WebSocketConfig};
use url::Url;
use zeroize::{Zeroize, Zeroizing};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Destination<'a> {
    Field(&'a str),
    Cookie(&'a str),
    LocalStorage(&'a str),
    Header(&'a str),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Injection<'a> {
    pub journey: &'a str,
    pub cdp: &'a str,
    pub key: &'a str,
    pub destination: Destination<'a>,
    pub submit: bool,
    pub mask_after: bool,
}

fn parse(s: &str) -> Result<Url> {
    let u = Url::parse(s).map_err(|_| Code::ErrOrigin)?;
    if !u.username().is_empty() || u.password().is_some() || !u.has_host() {
        return Err(Code::ErrOrigin.into());
    }
    Ok(u)
}
fn local(u: &Url) -> bool {
    matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}
// URL parsing normalizes numeric aliases such as 127.1. Check the original
// authority too, both for user input and the browser's discovery response.
fn cdp_url(raw: &str) -> Result<Url> {
    let u = parse(raw)?;
    let port = u.port().filter(|&n| n != 0).ok_or(Code::ErrOrigin)?;
    let (_, rest) = raw.split_once("://").ok_or(Code::ErrOrigin)?;
    let authority = rest.split('/').next().ok_or(Code::ErrOrigin)?;
    let host = u.host_str().ok_or(Code::ErrOrigin)?;
    if !local(&u)
        || !authority.eq_ignore_ascii_case(&format!("{host}:{port}"))
        || u.query().is_some()
        || u.fragment().is_some()
        || raw.chars().any(char::is_control)
        || !match u.scheme() {
            "http" => u.path() == "/",
            "ws" => u
                .path()
                .strip_prefix("/devtools/browser/")
                .is_some_and(|id| !id.is_empty()),
            _ => false,
        }
    {
        return Err(Code::ErrOrigin.into());
    }
    Ok(u)
}

/// Check a local browser endpoint without opening a connection.
pub fn validate_cdp_endpoint(raw: &str) -> Result<()> {
    cdp_url(raw).map(|_| ())
}

pub(super) fn endpoint_metadata(raw: &str) -> Result<String> {
    Ok(cdp_url(raw)?.to_string())
}

pub(super) fn origin_error(reason: &str) -> crate::Error {
    Code::ErrOrigin.with(json!({"reason":reason}))
}

pub(super) fn origin(s: &str) -> Result<String> {
    let u = parse(s)?;
    if !(u.scheme() == "https" || (u.scheme() == "http" && local(&u))) {
        return Err(Code::ErrOrigin.into());
    }
    Ok(u.origin().ascii_serialization())
}
fn property(v: &Value, k: &str) -> Result<String> {
    v[k].as_str().map(String::from).ok_or(Code::ErrCdp.into())
}
fn wipe(v: &mut Value) {
    match v {
        Value::String(s) => s.zeroize(),
        Value::Array(a) => a.iter_mut().for_each(wipe),
        Value::Object(o) => o.values_mut().for_each(wipe),
        _ => (),
    }
}
struct Packet(Value);
impl Drop for Packet {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

struct Connection {
    io: WebSocket<TcpStream>,
    endpoint: String,
    input_endpoint: String,
    session: Option<String>,
    id: u64,
}
#[derive(Serialize, Deserialize)]
struct Permission {
    #[serde(default)]
    id: String,
    #[serde(default)]
    cdp: Option<String>,
    endpoint: String,
    context: String,
    page: String,
    origin: String,
    scope: String,
    expires: i64,
}

impl Connection {
    fn connect(cdp: &str) -> Result<Self> {
        let input_endpoint = endpoint_metadata(cdp)?;
        let u = cdp_url(cdp)?;
        let ws = match u.scheme() {
            "ws" => u,
            "http" => {
                // Avoid resolving localhost through the system or a proxy.
                let host = if u.host_str() == Some("[::1]") {
                    "[::1]"
                } else {
                    "127.0.0.1"
                };
                let port = u.port().ok_or(Code::ErrOrigin)?;
                let client: ureq::Agent = ureq::Agent::config_builder()
                    .max_redirects(0)
                    .proxy(None)
                    .timeout_global(Some(Duration::from_secs(4)))
                    .build()
                    .into();
                let mut r = client
                    .get(format!("http://{host}:{port}/json/version"))
                    .call()
                    .map_err(|_| Code::ErrCdp)?;
                let info: Value =
                    serde_json::from_reader(r.body_mut().as_reader()).map_err(|_| Code::ErrCdp)?;
                let ws = cdp_url(&property(&info, "webSocketDebuggerUrl")?)?;
                if ws.scheme() != "ws" || ws.port() != Some(port) {
                    return Err(Code::ErrOrigin.into());
                }
                ws
            }
            _ => return Err(Code::ErrOrigin.into()),
        };
        let ip = if ws.host_str() == Some("[::1]") {
            std::net::Ipv6Addr::LOCALHOST.into()
        } else {
            std::net::Ipv4Addr::LOCALHOST.into()
        };
        let addr = SocketAddr::new(ip, ws.port().ok_or(Code::ErrOrigin)?);
        let timeout = Duration::from_secs(5);
        let tcp = TcpStream::connect_timeout(&addr, timeout).map_err(|_| Code::ErrCdp)?;
        tcp.set_read_timeout(Some(timeout))?;
        tcp.set_write_timeout(Some(timeout))?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(4 << 20))
            .max_frame_size(Some(4 << 20));
        let (io, _) =
            client_with_config(ws.as_str(), tcp, Some(config)).map_err(|_| Code::ErrCdp)?;
        Ok(Self {
            io,
            endpoint: hash(ws.as_str()),
            input_endpoint,
            session: None,
            id: 0,
        })
    }
    fn next(&mut self, until: Instant) -> Result<Packet> {
        loop {
            let left = until
                .checked_duration_since(Instant::now())
                .ok_or(Code::ErrTimeout)?;
            self.io
                .get_mut()
                .set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
            match self.io.read() {
                Ok(Message::Text(msg)) => {
                    return serde_json::from_str(msg.as_str())
                        .map(Packet)
                        .map_err(|_| Code::ErrCdp.into());
                }
                Ok(Message::Ping(_) | Message::Pong(_)) => continue,
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    return Err(Code::ErrTimeout.into());
                }
                _ => return Err(Code::ErrCdp.into()),
            }
        }
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Packet> {
        self.id += 1;
        let mut req = Packet(json!({"id":self.id,"method":method}));
        req.0["params"] = params;
        if let Some(s) = &self.session {
            req.0["sessionId"] = json!(s);
        }
        let msg = Zeroizing::new(serde_json::to_string(&req.0)?);
        drop(req);
        self.io
            .send(Message::text(msg.as_str()))
            .map_err(|_| Code::ErrCdp)?;
        drop(msg);
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let mut p = self.next(until)?;
            if p.0["id"] == self.id {
                if p.0.get("error").is_some() || p.0["result"].get("exceptionDetails").is_some() {
                    return Err(Code::ErrCdp.into());
                }
                return Ok(Packet(p.0["result"].take()));
            }
        }
    }
    fn page(&mut self, grant: &Permission) -> Result<String> {
        if grant.expires <= chrono::Utc::now().timestamp() {
            return Err(origin_error("AUTHORIZATION_EXPIRED"));
        }
        if grant.endpoint != self.endpoint
            || grant
                .cdp
                .as_ref()
                .is_some_and(|endpoint| *endpoint != self.input_endpoint)
        {
            return Err(origin_error("CDP_MISMATCH"));
        }
        let info = self.call("Target.getTargetInfo", json!({"targetId":grant.page}))?;
        let target = &info.0["targetInfo"];
        if target["browserContextId"] != grant.context
            || target["type"] != "page"
            || target["targetId"] != grant.page
        {
            return Err(origin_error("PAGE_CONTEXT_MISMATCH"));
        }
        let url = property(target, "url")?;
        if origin(&url).map_err(|_| origin_error("PAGE_ORIGIN_CHANGED"))? != grant.origin {
            return Err(origin_error("PAGE_ORIGIN_CHANGED"));
        }
        let result = self.call(
            "Target.attachToTarget",
            json!({"targetId":grant.page,"flatten":true}),
        )?;
        self.session = Some(property(&result.0, "sessionId")?);
        Ok(url)
    }
    // Keep values out of script source and away from page-defined JS overrides.
    fn isolated(&mut self, grant: &Permission, function: &str, args: Packet) -> Result<Packet> {
        let frame = self.call("Page.getFrameTree", json!({}))?;
        let main = &frame.0["frameTree"]["frame"];
        if grant.expires <= chrono::Utc::now().timestamp() {
            return Err(origin_error("AUTHORIZATION_EXPIRED"));
        }
        if origin(main["url"].as_str().ok_or(Code::ErrOrigin)?)
            .map_err(|_| origin_error("PAGE_ORIGIN_CHANGED"))?
            != grant.origin
        {
            return Err(origin_error("PAGE_ORIGIN_CHANGED"));
        }
        let world = self.call("Page.createIsolatedWorld", json!({"frameId":main["id"]}))?;
        let context = world.0["executionContextId"].as_i64().ok_or(Code::ErrCdp)?;
        self.call(
            "Runtime.callFunctionOn",
            json!({"executionContextId":context,"functionDeclaration":function,
                "arguments":[{"value":grant.origin},{"value":args.0}],
                "returnByValue":true,"awaitPromise":true,"silent":true}),
        )
    }
}

fn permission(repo: &Repo, vault: &Vault, journey: &str) -> Result<Permission> {
    let scope = repo.scope(journey)?;
    let bytes = vault.open(&format!("@permission/{scope}")).map_err(|e| {
        if e.code == Code::SecretMissing {
            Code::ErrManualRequired.into()
        } else {
            e
        }
    })?;
    let p: Permission = serde_json::from_slice(&bytes)?;
    validate_permission(&p, &scope, chrono::Utc::now().timestamp())?;
    Ok(p)
}

fn validate_permission(p: &Permission, scope: &str, now: i64) -> Result<()> {
    if p.scope != scope {
        return Err(origin_error("AUTHORIZATION_SCOPE_MISMATCH"));
    }
    if p.expires <= now {
        return Err(origin_error("AUTHORIZATION_EXPIRED"));
    }
    if p.id.is_empty() || p.cdp.is_none() {
        return Err(
            Code::ErrManualRequired.with(json!({"reason":"AUTHORIZATION_REAPPROVAL_REQUIRED"}))
        );
    }
    Ok(())
}

fn success(pattern: &str, url: &str, approved: &str) -> Result<bool> {
    if origin(url).map_err(|_| origin_error("PAGE_ORIGIN_CHANGED"))? != approved {
        return Err(origin_error("PAGE_ORIGIN_CHANGED"));
    }
    let url = parse(url)?;
    let prefix = pattern.strip_suffix('*');
    let expected = prefix.unwrap_or(pattern);
    if expected.is_empty() || expected.contains(['*', '?', '#']) {
        return Err(Code::ErrArguments.into());
    }
    let path = if expected.starts_with('/') {
        expected.to_string()
    } else {
        if origin(expected)? != approved {
            return Err(Code::ErrOrigin.into());
        }
        parse(expected)?.path().to_owned()
    };
    Ok(if prefix.is_some() {
        url.path().starts_with(&path)
    } else {
        url.path() == path
    })
}

fn allowed_header(name: &str, value: &str) -> bool {
    (name.eq_ignore_ascii_case("authorization")
        || (name.len() > 2 && name.to_ascii_lowercase().starts_with("x-")))
        && !value.trim().is_empty()
        && !value.chars().any(char::is_control)
}

fn storage_binding(grant: &Permission) -> Result<String> {
    Ok(hash(serde_json::to_vec(grant)?))
}

fn restore_data(mut state: Packet, grant: &Permission) -> Result<(Packet, Packet)> {
    if state.0["binding"] != storage_binding(grant)?
        || state.0["origins"][0]["origin"] != grant.origin
        || grant.expires <= chrono::Utc::now().timestamp()
    {
        return Err(Code::ErrOrigin.into());
    }
    let entries = Packet(state.0["origins"][0]["localStorage"].take());
    if !entries.0.as_array().is_some_and(|items| {
        items
            .iter()
            .all(|item| item["name"].is_string() && item["value"].is_string())
    }) {
        return Err(Code::ErrVaultIntegrity.into());
    }
    let url = parse(&grant.origin)?;
    let host = url.host_str().ok_or(Code::ErrOrigin)?;
    let mut params = Packet(json!({"cookies":[]}));
    for cookie in state.0["cookies"]
        .as_array()
        .ok_or(Code::ErrVaultIntegrity)?
    {
        if cookie["domain"]
            .as_str()
            .is_none_or(|d| d.trim_start_matches('.') != host)
            || !cookie["partitionKey"].is_null()
            || cookie["partitionKeyOpaque"] == true
            || (cookie["secure"] == true && url.scheme() != "https")
        {
            return Err(Code::ErrOrigin.into());
        }
        let mut item = Packet(json!({"url":grant.origin}));
        for key in ["name", "value", "path", "secure", "httpOnly", "sameSite"] {
            if let Some(value) = cookie.get(key) {
                item.0[key] = value.clone();
            }
        }
        if cookie["session"] != true {
            let expiry = cookie["expires"].as_f64().ok_or(Code::ErrVaultIntegrity)?;
            if expiry <= chrono::Utc::now().timestamp() as f64 {
                continue;
            }
            item.0["expires"] = json!(expiry);
        }
        params.0["cookies"]
            .as_array_mut()
            .ok_or(Code::ErrVaultIntegrity)?
            .push(item.0.take());
    }
    Ok((entries, params))
}

pub(super) fn issue(
    repo: &Repo,
    item: &super::Authorization,
    start: &str,
    commit: impl FnOnce(&mut Vault) -> Result<()>,
) -> Result<()> {
    let approved = origin(start)?;
    let url = parse(start)?;
    if url.query().is_some() || url.fragment().is_some() {
        return Err(Code::ErrOrigin.into());
    }
    let scope = repo.scope(&item.journey)?;
    let mut conn = Connection::connect(&item.cdp)?;
    let context = property(
        &conn.call("Target.createBrowserContext", json!({}))?.0,
        "browserContextId",
    )?;
    let result = (|| {
        let page = property(
            &conn
                .call(
                    "Target.createTarget",
                    json!({"url":start,"browserContextId":context}),
                )?
                .0,
            "targetId",
        )?;
        let permission = Permission {
            id: item.id.clone(),
            cdp: Some(item.cdp.clone()),
            endpoint: conn.endpoint.clone(),
            context: context.clone(),
            page,
            origin: approved,
            scope: scope.clone(),
            expires: item.expires_at.ok_or(Code::ErrConfig)?,
        };
        let mut vault = Vault::load(repo, true)?;
        vault.insert(
            &format!("@permission/{scope}"),
            Kind::Text,
            Some(permission.origin.clone()),
            &Zeroizing::new(serde_json::to_vec(&permission)?),
        )?;
        commit(&mut vault)
    })();
    if result.is_err() {
        let _ = conn.call(
            "Target.disposeBrowserContext",
            json!({"browserContextId":context}),
        );
    }
    result
}

impl Engine {
    /// Called solely by the trusted interactive editor. Grants expire after one hour.
    pub fn uat_authorize(&self, cwd: &Path, journey: &str, cdp: &str, start: &str) -> Result<()> {
        let request = self.uat_authorization_request(cwd, journey, start, cdp)?;
        self.uat_authorization_approve(cwd, &request, Some(start))?;
        Ok(())
    }

    pub fn uat_inject(&self, cwd: &Path, input: Injection<'_>) -> Result<Value> {
        check_key(input.key)?;
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let vault = Vault::load(&repo, false)?;
        let record = vault.record(input.key)?;
        let origin = record
            .origin
            .as_deref()
            .ok_or_else(|| origin_error("KEY_ORIGIN_UNBOUND"))?;
        if let Some(request) = repo.schema()?.get(input.key) {
            if request.kind != record.kind {
                return Err(origin_error("KEY_TYPE_MISMATCH"));
            }
            if request
                .origin
                .as_deref()
                .is_some_and(|expected| expected != origin)
            {
                return Err(origin_error("KEY_REQUEST_ORIGIN_MISMATCH"));
            }
        }
        let grant = permission(&repo, &vault, input.journey).map_err(|mut error| {
            if error.code == Code::ErrManualRequired
                || error.params["reason"] == "AUTHORIZATION_EXPIRED"
            {
                match super::authorization::pending_locked(&repo, input.journey, origin, input.cdp)
                {
                    Ok(request) => {
                        error.params["request_id"] = json!(request.id);
                    }
                    Err(queue_error) => return queue_error,
                }
            }
            error
        })?;
        if record.origin.as_deref() != Some(&grant.origin) {
            return Err(origin_error("KEY_AUTHORIZATION_ORIGIN_MISMATCH"));
        }
        let mut conn = Connection::connect(input.cdp)?;
        let url = conn.page(&grant)?;
        let value = vault.open(input.key)?;
        let code;
        let text = if record.kind == Kind::Totp {
            code = totp(&value, chrono::Utc::now().timestamp().max(0) as u64)?;
            code.as_str()
        } else {
            std::str::from_utf8(&value).map_err(|_| Code::ErrSecretFormat)?
        };
        let (action, name) = match input.destination {
            Destination::Field(css)
                if !css.is_empty() && !matches!(record.kind, Kind::Cookie | Kind::Token) =>
            {
                ("filled", css)
            }
            Destination::Cookie(name) if record.kind == Kind::Cookie => ("cookie", name),
            Destination::LocalStorage(name) if record.kind == Kind::Token => {
                ("local-storage", name)
            }
            Destination::Header(name)
                if record.kind == Kind::Token && allowed_header(name, text) =>
            {
                ("header", name)
            }
            _ => return Err(origin_error("KEY_DESTINATION_MISMATCH")),
        };
        if action != "filled" {
            check_key(name)?;
        }
        if action == "cookie" {
            let result = conn.call(
                "Network.setCookie",
                json!({"name":name,"value":text,"url":grant.origin,"path":"/",
                "httpOnly":true,"sameSite":"Strict","secure":url.starts_with("https:")}),
            )?;
            if result.0["success"] != true {
                return Err(Code::ErrCdp.into());
            }
        } else {
            // A one-request header stays on the approved origin, including on redirects.
            let args = Packet(json!([action, name, text, input.submit, input.mask_after]));
            if conn.isolated(&grant, FILL, args)?.0["result"]["value"] != true {
                return Err(Code::ErrCdp.into());
            }
        }
        Ok(json!({"key":input.key,"action":action}))
    }

    pub fn uat_restore_storage(&self, cwd: &Path, journey: &str, cdp: &str) -> Result<Value> {
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let vault = Vault::load(&repo, false)?;
        let grant = permission(&repo, &vault, journey)?;
        let key = format!("@storage/{}", grant.scope);
        if vault.record(&key)?.origin.as_deref() != Some(grant.origin.as_str()) {
            return Err(Code::ErrOrigin.into());
        }
        let state = Packet(
            serde_json::from_slice(&vault.open(&key)?).map_err(|_| Code::ErrVaultIntegrity)?,
        );
        let (entries, mut cookies) = restore_data(state, &grant)?;
        let mut conn = Connection::connect(cdp)?;
        conn.page(&grant)?;
        if conn.isolated(&grant, RESTORE, entries)?.0["result"]["value"] != true {
            return Err(Code::ErrOrigin.into());
        }
        conn.call("Network.setCookies", cookies.0.take())?;
        Ok(json!({"action":"restored"}))
    }

    pub fn uat_wait_login(
        &self,
        cwd: &Path,
        journey: &str,
        cdp: &str,
        pattern: &str,
        timeout: Duration,
    ) -> Result<Value> {
        let repo = self.uat_repo(cwd)?;
        let grant = permission(&repo, &Vault::load(&repo, false)?, journey)?;
        let mut conn = Connection::connect(cdp)?;
        conn.page(&grant)?;
        conn.call("Page.enable", json!({}))?;
        let frame = conn.call("Page.getFrameTree", json!({}))?;
        let mut url = property(&frame.0["frameTree"]["frame"], "url")?;
        let until = Instant::now() + timeout.min(Duration::from_secs(900));
        // Listen only for main-frame navigation. No DOM polling, request capture or tracing.
        while !success(pattern, &url, &grant.origin)? {
            let event = conn.next(until)?;
            if event.0["sessionId"].as_str() != conn.session.as_deref() {
                continue;
            }
            let params = &event.0["params"];
            match event.0["method"].as_str() {
                Some("Page.frameNavigated") if params["frame"]["parentId"].is_null() => {
                    url = property(&params["frame"], "url")?
                }
                Some("Page.navigatedWithinDocument")
                    if params["frameId"] == frame.0["frameTree"]["frame"]["id"] =>
                {
                    url = property(params, "url")?
                }
                _ => continue,
            }
        }
        if grant.expires <= chrono::Utc::now().timestamp() {
            return Err(origin_error("AUTHORIZATION_EXPIRED"));
        }
        let app = conn.isolated(&grant, SAVE, Packet(Value::Null))?;
        let storage = app.0["result"]["value"].as_array().ok_or(Code::ErrOrigin)?;
        let cookies = conn.call("Network.getCookies", json!({"urls":[grant.origin]}))?;
        let mut state = Packet(
            json!({"binding":storage_binding(&grant)?,"cookies":[],"origins":[{"origin":grant.origin,"localStorage":storage}]}),
        );
        let host = parse(&grant.origin)?
            .host_str()
            .ok_or(Code::ErrOrigin)?
            .to_owned();
        for cookie in cookies.0["cookies"].as_array().ok_or(Code::ErrCdp)? {
            if cookie["domain"]
                .as_str()
                .is_some_and(|d| d.trim_start_matches('.') == host)
                && cookie["partitionKey"].is_null()
                && cookie["partitionKeyOpaque"] != true
                && (cookie["secure"] != true || grant.origin.starts_with("https:"))
            {
                state.0["cookies"]
                    .as_array_mut()
                    .ok_or(Code::ErrCdp)?
                    .push(cookie.clone());
            }
        }
        let bytes = Zeroizing::new(serde_json::to_vec(&state.0)?);
        drop(state);
        let _lock = self.lock()?;
        let mut vault = Vault::load(&repo, false)?;
        if permission(&repo, &vault, journey)?.context != grant.context {
            return Err(Code::ErrOrigin.into());
        }
        vault.store(
            &format!("@storage/{}", grant.scope),
            Kind::Text,
            Some(grant.origin),
            &bytes,
        )?;
        Ok(json!({"status":"ready"}))
    }
}

const SAVE: &str = r#"(origin) => {
  if (location.origin !== origin || self !== top) return null;
  return Object.entries(localStorage).map(([name,value]) => ({name,value}));
}"#;

const RESTORE: &str = r#"(origin, items) => {
  if (location.origin !== origin || self !== top) return false;
  for (const {name, value} of items) localStorage.setItem(name, value);
  return true;
}"#;

const FILL: &str = r#"async (origin, [action, key, value, submit, mask]) => {
  if (location.origin !== origin || self !== top) return false;
  if (action === 'local-storage') { localStorage.setItem(key, value); return true; }
  if (action === 'header') {
    const target = new URL(location.href);
    target.search = target.hash = '';
    return (await fetch(target, {headers:{[key]:value},mode:'same-origin',redirect:'error',
      referrerPolicy:'no-referrer',cache:'no-store'})).ok;
  }
  const css = key.startsWith('@') ? '[data-ref="' + CSS.escape(key.slice(1)) + '"]' : key;
  const nodes = document.querySelectorAll(css);
  const el = nodes[0];
  if(nodes.length !== 1 || !el.getClientRects().length || el.matches(':disabled') ||
     el.readOnly || el.closest('[inert],[aria-disabled="true"],[aria-readonly="true"]')) return false;
  const input = el instanceof HTMLInputElement, area = el instanceof HTMLTextAreaElement;
  if (input && !['text','email','password','tel','number','search'].includes(el.type)) return false;
  if (!input && !area && !(el instanceof HTMLElement && el.isContentEditable)) return false;
  const form = input || area ? el.form : el.closest('form');
  if(form && new URL(form.action, location.href).origin !== origin) return false;
  if(submit && !form) return false;
  if (mask) {
    if (input) el.type='password';
    else {
      el.style.setProperty('-webkit-text-security', 'disc', 'important');
      if (getComputedStyle(el).getPropertyValue('-webkit-text-security') !== 'disc') return false;
    }
  }
  if (input || area) {
    const proto = input ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, value);
  } else el.textContent = value;
  el.dispatchEvent(new Event('input',{bubbles:true}));
  el.dispatchEvent(new Event('change',{bubbles:true}));
  if(submit && new URL(form.action, location.href).origin === origin) form.requestSubmit();
  return true;
}"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_scope_and_legacy_grants_have_distinct_safe_diagnostics() {
        let mut grant = Permission {
            id: "fixture".into(),
            cdp: Some("http://127.0.0.1:9222/".into()),
            endpoint: "fixture".into(),
            context: "isolated".into(),
            page: "page".into(),
            origin: "https://uat.example.invalid".into(),
            scope: "scope".into(),
            expires: 100,
        };
        assert_eq!(
            validate_permission(&grant, "scope", 100)
                .unwrap_err()
                .params["reason"],
            "AUTHORIZATION_EXPIRED"
        );
        assert_eq!(
            validate_permission(&grant, "other", 1).unwrap_err().params["reason"],
            "AUTHORIZATION_SCOPE_MISMATCH"
        );
        validate_permission(&grant, "scope", 1).unwrap();
        grant.id.clear();
        assert_eq!(
            validate_permission(&grant, "scope", 1).unwrap_err().code,
            Code::ErrManualRequired
        );
    }

    #[test]
    fn cdp_hosts_are_limited_to_loopback() {
        for host in ["127.0.0.1", "localhost", "LOCALHOST", "[::1]"] {
            validate_cdp_endpoint(&format!("http://{host}:9222")).unwrap();
            validate_cdp_endpoint(&format!("ws://{host}:9222/devtools/browser/test")).unwrap();
        }
        for host in [
            "192.168.1.10",
            "10.0.0.2",
            "8.8.8.8",
            "[2001:db8::1]",
            "[::ffff:127.0.0.1]",
            "localhost.example.invalid",
            "localhost.",
            "localhost@127.0.0.1",
            "127.0.0.2",
            "127.1",
            "2130706433",
            "0x7f000001",
            "%6cocalhost",
        ] {
            for raw in [
                format!("http://{host}:9222"),
                format!("ws://{host}:9222/devtools/browser/test"),
            ] {
                assert_eq!(
                    validate_cdp_endpoint(&raw).unwrap_err().code,
                    Code::ErrOrigin,
                    "{raw}"
                );
            }
        }
        for raw in [
            "http://localhost",
            "http://127.0.0.1:0",
            "https://localhost:9222",
            "http://localhost:9222/json",
            "ws://localhost:9222/devtools/page/1",
            "ws://localhost:9222/devtools/browser/1#fragment",
            "http://localhost:9222/?query",
        ] {
            assert_eq!(
                validate_cdp_endpoint(raw).unwrap_err().code,
                Code::ErrOrigin,
                "{raw}"
            );
        }
    }

    #[test]
    fn headers_require_a_single_safe_name_and_value() {
        assert!(allowed_header("Authorization", "fixture"));
        assert!(allowed_header("X-Test", "fixture"));
        for name in ["Cookie", "Proxy-Authorization", "Authorization-Extra", "X-"] {
            assert!(!allowed_header(name, "fixture"));
        }
        assert!(!allowed_header("Authorization", "a\r\nb"));
        assert!(!allowed_header("Authorization", " "));
    }

    #[test]
    fn storage_is_bound_to_the_current_grant_and_host_only() {
        let mut grant = Permission {
            id: "fixture".into(),
            cdp: None,
            endpoint: "fixture".into(),
            context: "ctx".into(),
            page: "page".into(),
            origin: "https://uat.example.invalid".into(),
            scope: "test".into(),
            expires: chrono::Utc::now().timestamp() + 600,
        };
        let state = json!({"binding":storage_binding(&grant).unwrap(),
            "origins":[{"origin":grant.origin,"localStorage":[{"name":"a","value":"fixture"}]}],
            "cookies":[{"domain":".uat.example.invalid","name":"sample","value":"fixture",
                        "path":"/","session":true,"secure":true,"httpOnly":true}]});
        let (_, cookies) = restore_data(Packet(state.clone()), &grant).unwrap();
        let cookie = &cookies.0["cookies"][0];
        assert!(cookie.get("domain").is_none() && cookie["url"] == grant.origin);
        assert_eq!(cookie["httpOnly"], true);
        let mut foreign = state.clone();
        foreign["cookies"][0]["domain"] = json!(".example.invalid");
        assert!(restore_data(Packet(foreign), &grant).is_err());
        grant.context = "other".into();
        assert!(restore_data(Packet(state), &grant).is_err());
    }

    #[test]
    fn login_requires_the_authorized_origin_and_a_matching_path() {
        let approved = "https://uat.example.invalid";
        let complete = "https://uat.example.invalid/done/account";
        assert!(success("/done/*", complete, approved).unwrap());
        assert!(!success("/done", complete, approved).unwrap());
        assert!(
            success(
                "https://uat.example.invalid/done/account",
                complete,
                approved
            )
            .unwrap()
        );
        assert!(success("/done/*", "https://other.invalid/done/account", approved).is_err());
        assert!(origin("http://example.invalid").is_err());
        assert!(origin("https://user@example.invalid/").is_err());
        assert!(Connection::connect("ws://example.invalid:9999/devtools/browser/test").is_err());
    }
}
