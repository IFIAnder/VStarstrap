//! Roblox account sign-in through the cross-device quick login code (the same
//! flow as roblox.com/crossdevicelogin/ConfirmCode) and friends / presence
//! helpers. Only public Roblox endpoints are used; the session cookie is kept
//! in the app data directory and never sent to the launcher WebView.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT, CONTENT_TYPE, COOKIE, SET_COOKIE};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

const LOGIN_API: &str = "https://apis.roblox.com/auth-token-service/v1/login";
const AUTH_API: &str = "https://auth.roblox.com";
const USERS_API: &str = "https://users.roblox.com";
const FRIENDS_API: &str = "https://friends.roblox.com";
const PRESENCE_API: &str = "https://presence.roblox.com";
const GAMES_API: &str = "https://games.roblox.com";
const THUMB_API: &str = "https://thumbnails.roblox.com";
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MAX_QR_BYTES: usize = 512 * 1024;

/// A login request waiting for the user to confirm the code in the Roblox app.
#[derive(Clone, Debug)]
pub(crate) struct PendingLogin {
    pub code: String,
    pub private_key: String,
    pub csrf: Option<String>,
}

/// The signed-in session. Never serialized to the WebView.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredAccount {
    /// Full cookie header value, e.g. `.ROBLOSECURITY=...`.
    pub cookie: String,
    pub user_id: u64,
    pub name: String,
    pub display_name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProfile {
    pub user_id: u64,
    pub name: String,
    pub display_name: String,
    pub avatar_url: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub logged_in: bool,
    pub profile: Option<AccountProfile>,
    /// Every saved account (for the switcher); never contains cookies.
    pub accounts: Vec<AccountSummary>,
}

/// One saved account as shown in the account switcher.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    pub user_id: u64,
    pub name: String,
    pub display_name: String,
    pub avatar_url: String,
    pub active: bool,
}

/// An incoming friend request waiting for accept / decline.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendRequest {
    pub user_id: u64,
    pub name: String,
    pub display_name: String,
    pub avatar_url: String,
    pub sent_at: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginStart {
    pub code: String,
    /// QR code image as a data URL; empty when the image could not be fetched.
    pub qr: String,
    pub expires_in_secs: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginPoll {
    /// pending | validated | cancelled | expired
    pub status: String,
    pub profile: Option<AccountProfile>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendCard {
    pub user_id: u64,
    pub name: String,
    pub display_name: String,
    pub avatar_url: String,
    /// 0 offline, 1 online, 2 in game, 3 in studio
    pub presence_type: u8,
    pub place_id: Option<u64>,
    pub root_place_id: Option<u64>,
    pub universe_id: Option<u64>,
    /// Server instance (job) id, when the friend is playing.
    pub game_id: Option<String>,
    pub game_name: String,
    /// Icon of the game the friend is currently playing (empty when unknown).
    pub game_icon: String,
    pub last_online: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendsSnapshot {
    pub profile: AccountProfile,
    pub friends: Vec<FriendCard>,
    pub pinned: Vec<u64>,
    pub updated_at: String,
}

#[derive(Clone, Debug, Default)]
struct Presence {
    presence_type: u8,
    place_id: Option<u64>,
    root_place_id: Option<u64>,
    universe_id: Option<u64>,
    game_id: Option<String>,
    last_location: String,
    last_online: Option<String>,
}

fn client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(25))
        .connect_timeout(Duration::from_secs(12))
        .user_agent(BROWSER_UA)
        .build()
        .map_err(|e| format!("无法初始化网络请求：{e}"))
}

fn network_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "连接 Roblox 超时，请检查网络后重试".into()
    } else {
        format!("无法连接 Roblox：{error}")
    }
}

// ---- Account store: several Roblox accounts, cookies encrypted at rest ----

/// Prefix of a DPAPI-protected cookie (base64 of the protected bytes).
const SECRET_DPAPI: &str = "dpapi:";
/// Prefix used only when no DPAPI is available (non-Windows builds).
const SECRET_PLAIN: &str = "plain:";

/// One saved account. The cookie is encrypted with DPAPI (CurrentUser) on
/// Windows, so `account.json` never holds a readable session token; the
/// plaintext only exists in memory while the app is running.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AccountRecord {
    pub user_id: u64,
    pub name: String,
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: String,
    /// Protected `.ROBLOSECURITY=...` cookie header value.
    #[serde(default)]
    pub cookie: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AccountStore {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    active: u64,
    #[serde(default)]
    accounts: Vec<AccountRecord>,
}

fn account_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?.join("account.json"))
}

#[cfg(windows)]
fn protect_secret(value: &str) -> Result<String, String> {
    let bytes = dpapi::protect(value.as_bytes())?;
    Ok(format!("{SECRET_DPAPI}{}", STANDARD.encode(bytes)))
}

#[cfg(not(windows))]
fn protect_secret(value: &str) -> Result<String, String> {
    Ok(format!("{SECRET_PLAIN}{}", STANDARD.encode(value)))
}

fn reveal_secret(stored: &str) -> Result<String, String> {
    if let Some(encoded) = stored.strip_prefix(SECRET_DPAPI) {
        let bytes = STANDARD.decode(encoded).map_err(|error| format!("无法读取账号凭据：{error}"))?;
        #[cfg(windows)]
        {
            let plain = dpapi::unprotect(&bytes)?;
            return String::from_utf8(plain).map_err(|error| format!("无法读取账号凭据：{error}"));
        }
        #[cfg(not(windows))]
        {
            let _ = bytes;
            return Err("仅 Windows 支持读取加密的账号凭据".into());
        }
    }
    if let Some(encoded) = stored.strip_prefix(SECRET_PLAIN) {
        let bytes = STANDARD.decode(encoded).map_err(|error| format!("无法读取账号凭据：{error}"))?;
        return String::from_utf8(bytes).map_err(|error| format!("无法读取账号凭据：{error}"));
    }
    // Legacy plaintext cookie written by versions before the encrypted store.
    Ok(stored.to_owned())
}

fn load_store(app: &AppHandle) -> AccountStore {
    let Ok(path) = account_path(app) else { return AccountStore::default() };
    let Ok(raw) = fs::read_to_string(path) else { return AccountStore::default() };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else { return AccountStore::default() };
    if value.get("accounts").is_some() {
        let Ok(mut store) = serde_json::from_value::<AccountStore>(value) else { return AccountStore::default() };
        if !store.accounts.iter().any(|item| item.user_id == store.active) {
            store.active = store.accounts.first().map(|item| item.user_id).unwrap_or(0);
        }
        return store;
    }
    // Legacy single-account layout: `{cookie, userId, name, displayName}`.
    let Ok(legacy) = serde_json::from_value::<StoredAccount>(value) else { return AccountStore::default() };
    if legacy.cookie.is_empty() || legacy.user_id == 0 {
        return AccountStore::default();
    }
    let record = AccountRecord {
        user_id: legacy.user_id,
        name: legacy.name.clone(),
        display_name: legacy.display_name.clone(),
        avatar_url: String::new(),
        cookie: protect_secret(&legacy.cookie).unwrap_or_else(|_| legacy.cookie.clone()),
    };
    let store = AccountStore { version: 2, active: legacy.user_id, accounts: vec![record] };
    // Re-save right away so the plaintext cookie is replaced by the protected one.
    let _ = save_store(app, &store);
    store
}

fn save_store(app: &AppHandle, store: &AccountStore) -> Result<(), String> {
    let path = account_path(app)?;
    let text = serde_json::to_string_pretty(store).map_err(|error| error.to_string())?;
    write_text_atomic(&path, &format!("{text}\n"))
}

fn load_account(app: &AppHandle) -> Option<StoredAccount> {
    let store = load_store(app);
    let record = store
        .accounts
        .iter()
        .find(|item| item.user_id == store.active)
        .or_else(|| store.accounts.first())?;
    let cookie = reveal_secret(&record.cookie).ok()?;
    (!cookie.is_empty() && record.user_id > 0).then(|| StoredAccount {
        cookie,
        user_id: record.user_id,
        name: record.name.clone(),
        display_name: record.display_name.clone(),
    })
}

/// The active launcher session. RB-Linker reads this instead of asking the
/// user to paste the same Roblox cookie a second time.
pub(crate) fn active_account(app: &AppHandle) -> Option<StoredAccount> {
    load_account(app)
}

fn save_account(app: &AppHandle, account: &StoredAccount) -> Result<(), String> {
    let mut store = load_store(app);
    let protected = protect_secret(&account.cookie)?;
    let avatar = store
        .accounts
        .iter()
        .find(|item| item.user_id == account.user_id)
        .map(|item| item.avatar_url.clone())
        .unwrap_or_default();
    let record = AccountRecord {
        user_id: account.user_id,
        name: account.name.clone(),
        display_name: account.display_name.clone(),
        avatar_url: avatar,
        cookie: protected,
    };
    if let Some(existing) = store.accounts.iter_mut().find(|item| item.user_id == account.user_id) {
        *existing = record;
    } else {
        store.accounts.insert(0, record);
    }
    store.accounts.truncate(10);
    store.active = account.user_id;
    store.version = 2;
    save_store(app, &store)
}

/// Removes the active account (sign-out) and falls back to the next saved one.
fn forget_account(app: &AppHandle) -> Result<(), String> {
    remove_friends_cache(app);
    let mut store = load_store(app);
    let active = store.active;
    store.accounts.retain(|item| item.user_id != active);
    store.active = store.accounts.first().map(|item| item.user_id).unwrap_or(0);
    if store.accounts.is_empty() {
        let path = account_path(app)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
        }
    } else {
        save_store(app, &store)
    }
}

fn account_list(app: &AppHandle) -> Vec<AccountSummary> {
    let store = load_store(app);
    store
        .accounts
        .iter()
        .map(|item| AccountSummary {
            user_id: item.user_id,
            name: item.name.clone(),
            display_name: item.display_name.clone(),
            avatar_url: item.avatar_url.clone(),
            active: item.user_id == store.active,
        })
        .collect()
}

/// Remembers the avatar URL of an account so the switcher can draw it without
/// another network round-trip.
fn remember_avatar(app: &AppHandle, profile: &AccountProfile) {
    if profile.avatar_url.is_empty() {
        return;
    }
    let mut store = load_store(app);
    if let Some(record) = store.accounts.iter_mut().find(|item| item.user_id == profile.user_id) {
        if record.avatar_url != profile.avatar_url {
            record.avatar_url = profile.avatar_url.clone();
            let _ = save_store(app, &store);
        }
    }
}

/// Switches the active account without signing in again.
pub(crate) fn switch_account(app: &AppHandle, user_id: u64) -> Result<AccountStatus, String> {
    let mut store = load_store(app);
    if !store.accounts.iter().any(|item| item.user_id == user_id) {
        return Err("没有保存这个 Roblox 账号".into());
    }
    store.active = user_id;
    save_store(app, &store)?;
    remove_friends_cache(app);
    *lock(&app.state::<RuntimeState>().account_login) = None;
    status(app)
}

/// Forgets a saved account; if it was active the next one becomes active.
pub(crate) fn remove_account(app: &AppHandle, user_id: u64) -> Result<AccountStatus, String> {
    if user_id == 0 {
        return Err("账号 ID 无效".into());
    }
    let mut store = load_store(app);
    store.accounts.retain(|item| item.user_id != user_id);
    if store.active == user_id || !store.accounts.iter().any(|item| item.user_id == store.active) {
        store.active = store.accounts.first().map(|item| item.user_id).unwrap_or(0);
    }
    if store.accounts.is_empty() {
        let path = account_path(app)?;
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(error)),
        }
    } else {
        save_store(app, &store)?;
    }
    remove_friends_cache(app);
    if store.active != user_id {
        *lock(&app.state::<RuntimeState>().account_login) = None;
    }
    status(app)
}

fn friends_cache_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?.join("friends-cache.json"))
}

fn remove_friends_cache(app: &AppHandle) {
    if let Ok(path) = friends_cache_path(app) {
        let _ = fs::remove_file(path);
    }
}

/// Cached snapshot on disk so that opening the friends window is instant; it is
/// only replaced when the user explicitly refreshes (or on the first fetch).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredFriendsCache {
    user_id: u64,
    profile: AccountProfile,
    friends: Vec<FriendCard>,
    updated_at: String,
}

fn load_friends_cache(app: &AppHandle, account: &StoredAccount) -> Option<FriendsSnapshot> {
    let path = friends_cache_path(app).ok()?;
    let raw = fs::read_to_string(path).ok()?;
    let cache: StoredFriendsCache = serde_json::from_str(&raw).ok()?;
    if cache.user_id != account.user_id {
        return None;
    }
    Some(FriendsSnapshot {
        profile: cache.profile,
        friends: cache.friends,
        pinned: pinned_friends(app),
        updated_at: cache.updated_at,
    })
}

fn save_friends_cache(app: &AppHandle, snapshot: &FriendsSnapshot) {
    let Ok(path) = friends_cache_path(app) else { return };
    let cache = StoredFriendsCache {
        user_id: snapshot.profile.user_id,
        profile: snapshot.profile.clone(),
        friends: snapshot.friends.clone(),
        updated_at: snapshot.updated_at.clone(),
    };
    if let Ok(text) = serde_json::to_string(&cache) {
        let _ = write_text_atomic(&path, &format!("{text}\n"));
    }
}

/// Pinned friend ids live in the Rust-owned part of the config so the launcher
/// settings file stays the single source of truth.
fn pinned_friends(app: &AppHandle) -> Vec<u64> {
    read_config(app)
        .ok()
        .and_then(|config| {
            config["friendsPinned"]
                .as_array()
                .map(|items| items.iter().filter_map(Value::as_u64).collect())
        })
        .unwrap_or_default()
}

fn extract_cookie(set_cookie: &str) -> Option<String> {
    let marker = ".ROBLOSECURITY=";
    let start = set_cookie.find(marker)? + marker.len();
    let rest = &set_cookie[start..];
    let value = rest.split(';').next()?.trim();
    (!value.is_empty()).then(|| format!(".ROBLOSECURITY={value}"))
}

fn request_with_cookie(
    client: &Client,
    url: &str,
    cookie: Option<&str>,
) -> Result<reqwest::blocking::Response, String> {
    let mut request = client.get(url).header(ACCEPT, "application/json");
    if let Some(cookie) = cookie {
        request = request.header(COOKIE, cookie);
    }
    request.send().map_err(network_error)
}

/// Verifies the stored cookie with the official "who am I" endpoint.
fn authenticated(client: &Client, account: &StoredAccount) -> Result<Option<Value>, String> {
    let response = request_with_cookie(client, &format!("{USERS_API}/v1/users/authenticated"), Some(&account.cookie))?;
    let status = response.status().as_u16();
    if status == 200 {
        return Ok(response.json::<Value>().ok());
    }
    // Only a 401 proves the session is invalid. A 403 can come from a blocked
    // region or a middlebox and must not sign the saved account out.
    if status == 401 {
        return Ok(None);
    }
    Err(format!("Roblox 返回 HTTP {status}"))
}

/// Headshot URLs for a list of user ids, in batches the thumbnail API accepts.
fn avatars(client: &Client, ids: &[u64]) -> HashMap<u64, String> {
    let mut result = HashMap::new();
    for chunk in ids.chunks(50) {
        let joined = chunk.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
        let url = format!("{THUMB_API}/v1/users/avatar-headshot?userIds={joined}&size=150x150&format=Png&isCircular=true");
        let Ok(response) = client.get(url).send() else { continue };
        if !response.status().is_success() {
            continue;
        }
        let Ok(body) = response.json::<Value>() else { continue };
        for item in body["data"].as_array().into_iter().flatten() {
            if item["state"] != "Completed" {
                continue;
            }
            if let (Some(id), Some(url)) = (item["targetId"].as_u64(), item["imageUrl"].as_str()) {
                if url.starts_with("https://") && url.len() <= 512 {
                    result.insert(id, url.to_owned());
                }
            }
        }
    }
    result
}

fn profile_for(client: &Client, account: &StoredAccount) -> AccountProfile {
    let mut images = avatars(client, &[account.user_id]);
    AccountProfile {
        user_id: account.user_id,
        name: account.name.clone(),
        display_name: account.display_name.clone(),
        avatar_url: images.remove(&account.user_id).unwrap_or_default(),
    }
}

pub(crate) fn status(app: &AppHandle) -> Result<AccountStatus, String> {
    let Some(account) = load_account(app) else {
        return Ok(AccountStatus { logged_in: false, profile: None, accounts: account_list(app) });
    };
    let client = client()?;
    match authenticated(&client, &account) {
        Ok(Some(_user)) => {
            let profile = profile_for(&client, &account);
            remember_avatar(app, &profile);
            Ok(AccountStatus { logged_in: true, profile: Some(profile), accounts: account_list(app) })
        }
        Ok(None) => {
            let _ = forget_account(app);
            Ok(AccountStatus { logged_in: false, profile: None, accounts: account_list(app) })
        }
        Err(_) => {
            // Roblox unreachable (offline, blocked or a transient error): keep
            // the saved account signed in with the locally stored profile.
            let avatar_url = load_store(app)
                .accounts
                .iter()
                .find(|item| item.user_id == account.user_id)
                .map(|item| item.avatar_url.clone())
                .unwrap_or_default();
            let profile = AccountProfile {
                user_id: account.user_id,
                name: account.name.clone(),
                display_name: account.display_name.clone(),
                avatar_url,
            };
            Ok(AccountStatus { logged_in: true, profile: Some(profile), accounts: account_list(app) })
        }
    }
}

/// Starts a cross-device quick login: returns the one-time code and its QR.
pub(crate) fn login_start(app: &AppHandle) -> Result<LoginStart, String> {
    let client = client()?;
    let response = client
        .post(format!("{LOGIN_API}/create"))
        .header(ACCEPT, "application/json")
        .send()
        .map_err(network_error)?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("创建快捷登录会话失败（HTTP {status}）"));
    }
    let body: Value = response.json().map_err(|e| format!("无法解析登录响应：{e}"))?;
    let code = body["code"].as_str().unwrap_or_default().trim().to_owned();
    let private_key = body["privateKey"].as_str().unwrap_or_default().trim().to_owned();
    let image = body["imagePath"].as_str().unwrap_or_default().to_owned();
    if code.is_empty() || private_key.is_empty() {
        return Err("登录响应缺少必要字段".into());
    }
    let mut qr = String::new();
    if !image.is_empty() && image.starts_with('/') {
        if let Ok(response) = client
            .get(format!("https://apis.roblox.com/auth-token-service{image}"))
            .header(ACCEPT, "image/*")
            .send()
        {
            if response.status().is_success() {
                if let Ok(bytes) = response.bytes() {
                    if !bytes.is_empty() && bytes.len() <= MAX_QR_BYTES {
                        qr = format!("data:image/png;base64,{}", STANDARD.encode(&bytes));
                    }
                }
            }
        }
    }
    let state = app.state::<RuntimeState>();
    *lock(&state.account_login) = Some(PendingLogin { code: code.clone(), private_key, csrf: None });
    Ok(LoginStart { code, qr, expires_in_secs: 120 })
}

fn login_poll_once(app: &AppHandle) -> Result<LoginPoll, String> {
    let state = app.state::<RuntimeState>();
    let Some(pending) = lock(&state.account_login).clone() else {
        return Err("登录请求已结束，请重新开始".into());
    };
    let client = client()?;
    let payload = json!({"code": pending.code, "privateKey": pending.private_key}).to_string();
    let send = |csrf: Option<&str>| -> Result<reqwest::blocking::Response, String> {
        let mut request = client
            .post(format!("{LOGIN_API}/status"))
            .header(CONTENT_TYPE, "application/json");
        if let Some(token) = csrf {
            request = request.header("x-csrf-token", token);
        }
        request.body(payload.clone()).send().map_err(network_error)
    };
    let mut csrf = pending.csrf.clone();
    let mut response = send(csrf.as_deref())?;
    if response.status().as_u16() == 403 {
        // Roblox asks for an XSRF token on the first POST; the header it replies
        // with is the one the next request (and the final login) must reuse.
        let token = response
            .headers()
            .get("x-csrf-token")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
            .filter(|token| !token.is_empty());
        if let Some(token) = token {
            csrf = Some(token);
            {
                let mut guard = lock(&state.account_login);
                if let Some(entry) = guard.as_mut() {
                    entry.csrf = csrf.clone();
                }
            }
            response = send(csrf.as_deref())?;
        }
    }
    let status = response.status().as_u16();
    if status == 400 {
        *lock(&state.account_login) = None;
        return Ok(LoginPoll {
            status: "expired".into(),
            profile: None,
            message: Some("登录码已过期，请重新开始登录".into()),
        });
    }
    if status != 200 {
        return Err(format!("查询登录状态失败（HTTP {status}）"));
    }
    let body: Value = response.json().map_err(|e| format!("无法解析登录状态：{e}"))?;
    let state_text = body["status"].as_str().unwrap_or_default().to_owned();
    match state_text.as_str() {
        "Validated" => {
            let profile = complete_login(app, &client, &pending, csrf.as_deref())?;
            Ok(LoginPoll { status: "validated".into(), profile: Some(profile), message: None })
        }
        "Cancelled" => {
            *lock(&state.account_login) = None;
            Ok(LoginPoll {
                status: "cancelled".into(),
                profile: None,
                message: Some("已在 Roblox 端取消登录".into()),
            })
        }
        "Expired" | "TimedOut" => {
            *lock(&state.account_login) = None;
            Ok(LoginPoll {
                status: "expired".into(),
                profile: None,
                message: Some("登录码已过期，请重新开始登录".into()),
            })
        }
        _ => {
            let account = body["accountName"].as_str().filter(|name| !name.is_empty()).map(str::to_owned);
            let message = account.map(|name| format!("已确认账号 {name}，正在完成登录…"));
            Ok(LoginPoll { status: "pending".into(), profile: None, message })
        }
    }
}

fn complete_login(
    app: &AppHandle,
    client: &Client,
    pending: &PendingLogin,
    csrf: Option<&str>,
) -> Result<AccountProfile, String> {
    let token = csrf.ok_or_else(|| "缺少登录校验令牌，请重新开始登录".to_string())?;
    let body = json!({
        "ctype": "AuthToken",
        "cvalue": pending.code,
        "password": pending.private_key,
    })
    .to_string();
    let response = client
        .post(format!("{AUTH_API}/v2/login"))
        .header(CONTENT_TYPE, "application/json")
        .header("x-csrf-token", token)
        .body(body)
        .send()
        .map_err(network_error)?;
    let status = response.status().as_u16();
    let cookie = response
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(extract_cookie);
    let parsed: Value = response.json().unwrap_or(Value::Null);
    if status != 200 {
        let message = parsed["errors"][0]["message"].as_str().unwrap_or_default().to_owned();
        return Err(if message.is_empty() {
            format!("登录失败（HTTP {status}）")
        } else {
            format!("登录失败：{message}")
        });
    }
    let cookie = cookie.ok_or_else(|| "Roblox 未返回登录凭据".to_string())?;
    let user = &parsed["user"];
    let user_id = user["id"].as_u64().ok_or("登录响应缺少用户信息")?;
    let name = user["name"].as_str().unwrap_or_default().to_owned();
    let display_name = user["displayName"].as_str().filter(|s| !s.is_empty()).unwrap_or(&name).to_owned();
    let account = StoredAccount { cookie, user_id, name, display_name };
    save_account(app, &account)?;
    *lock(&app.state::<RuntimeState>().account_login) = None;
    let profile = profile_for(client, &account);
    remember_avatar(app, &profile);
    Ok(profile)
}

/// One poll of the pending quick login. Called in a loop by the WebView.
pub(crate) fn login_poll(app: &AppHandle) -> Result<LoginPoll, String> {
    login_poll_once(app)
}

/// Cancels a pending quick login so the code cannot be redeemed afterwards.
pub(crate) fn login_cancel(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<RuntimeState>();
    let pending = lock(&state.account_login).take();
    let Some(pending) = pending else { return Ok(()) };
    if let Ok(client) = client() {
        let body = json!({"code": pending.code}).to_string();
        let _ = client
            .post(format!("{LOGIN_API}/cancel"))
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send();
    }
    Ok(())
}

pub(crate) fn logout(app: &AppHandle) -> Result<(), String> {
    if let Some(account) = load_account(app) {
        if let Ok(client) = client() {
            // Roblox requires an XSRF token for the logout POST; the first reply
            // carries it in the header. Best effort: local sign-out always wins.
            if let Ok(first) = client
                .post(format!("{AUTH_API}/v2/logout"))
                .header(COOKIE, &account.cookie)
                .send()
            {
                if first.status().as_u16() == 403 {
                    if let Some(token) = first
                        .headers()
                        .get("x-csrf-token")
                        .and_then(|value| value.to_str().ok())
                        .map(str::to_owned)
                    {
                        let _ = client
                            .post(format!("{AUTH_API}/v2/logout"))
                            .header(COOKIE, &account.cookie)
                            .header("x-csrf-token", token)
                            .send();
                    }
                }
            }
        }
    }
    *lock(&app.state::<RuntimeState>().account_login) = None;
    forget_account(app)
}

fn presence(client: &Client, cookie: &str, ids: &[u64]) -> HashMap<u64, Presence> {
    let mut map = HashMap::new();
    for chunk in ids.chunks(100) {
        let body = json!({"userIds": chunk}).to_string();
        let Ok(response) = client
            .post(format!("{PRESENCE_API}/v1/presence/users"))
            .header(COOKIE, cookie)
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
        else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let Ok(parsed) = response.json::<Value>() else { continue };
        let items = parsed["userPresences"]
            .as_array()
            .or_else(|| parsed["presenceResponses"].as_array());
        for item in items.into_iter().flatten() {
            let Some(id) = item["userId"].as_u64() else { continue };
            map.insert(
                id,
                Presence {
                    presence_type: item["userPresenceType"].as_u64().unwrap_or(0) as u8,
                    place_id: item["placeId"].as_u64().filter(|&value| value != 0),
                    root_place_id: item["rootPlaceId"].as_u64().filter(|&value| value != 0),
                    universe_id: item["universeId"].as_u64().filter(|&value| value != 0),
                    game_id: item["gameId"].as_str().filter(|value| !value.is_empty()).map(str::to_owned),
                    last_location: item["lastLocation"].as_str().unwrap_or_default().to_owned(),
                    last_online: item["lastOnline"].as_str().filter(|value| !value.is_empty()).map(str::to_owned),
                },
            );
        }
    }
    map
}

fn game_names(client: &Client, cookie: &str, universes: &[u64]) -> HashMap<u64, String> {
    let mut map = HashMap::new();
    for chunk in universes.chunks(50) {
        let joined = chunk.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
        let Ok(response) = client
            .get(format!("{GAMES_API}/v1/games?universeIds={joined}"))
            .header(COOKIE, cookie)
            .send()
        else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let Ok(parsed) = response.json::<Value>() else { continue };
        for item in parsed["data"].as_array().into_iter().flatten() {
            if let (Some(id), Some(name)) = (item["id"].as_u64(), item["name"].as_str()) {
                map.insert(id, name.to_owned());
            }
        }
    }
    map
}

/// The friends endpoint only carries user ids for some accounts (the `name`
/// and `displayName` fields come back empty), so resolve those in batches.
fn user_names(client: &Client, cookie: &str, ids: &[u64]) -> HashMap<u64, (String, String)> {
    let mut map = HashMap::new();
    // The users endpoint accepts up to 200 ids per call and is rate limited
    // (30 requests per minute), so 349 friends only take two calls. Retry a
    // few times when the limit is hit instead of dropping a whole chunk.
    for chunk in ids.chunks(200) {
        let body = json!({"userIds": chunk}).to_string();
        let mut parsed: Option<Value> = None;
        for attempt in 0..4 {
            let response = client
                .post(format!("{USERS_API}/v1/users"))
                .header(COOKIE, cookie)
                .header(CONTENT_TYPE, "application/json")
                .body(body.clone())
                .send();
            let Ok(response) = response else { break };
            let status = response.status().as_u16();
            if status == 429 {
                let header = |name: &str| {
                    response
                        .headers()
                        .get(name)
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.trim().parse::<u64>().ok())
                };
                let wait = header("retry-after")
                    .or_else(|| header("x-ratelimit-reset"))
                    .unwrap_or(2u64.saturating_mul(attempt as u64 + 1))
                    .clamp(1, 15);
                thread::sleep(Duration::from_secs(wait));
                continue;
            }
            if status == 200 {
                parsed = response.json::<Value>().ok();
            }
            break;
        }
        let Some(parsed) = parsed else { continue };
        for item in parsed["data"].as_array().into_iter().flatten() {
            let Some(id) = item["id"].as_u64() else { continue };
            let name = item["name"].as_str().unwrap_or_default().to_owned();
            if name.is_empty() {
                continue;
            }
            let display_name = item["displayName"]
                .as_str()
                .filter(|value| !value.is_empty())
                .unwrap_or(&name)
                .to_owned();
            map.insert(id, (name, display_name));
        }
    }
    map
}

/// Cached user names keyed by user id, so opening the friends window does not
/// have to re-fetch every name (the users endpoint allows 30 calls a minute).
fn load_name_cache(app: &AppHandle) -> HashMap<u64, (String, String)> {
    let Ok(path) = data_dir(app).map(|dir| dir.join("friend-names.json")) else {
        return HashMap::new();
    };
    let Ok(text) = fs::read_to_string(&path) else { return HashMap::new() };
    let Ok(value) = serde_json::from_str::<Value>(&text) else { return HashMap::new() };
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, item)| {
            let id = key.parse::<u64>().ok()?;
            let name = item["name"].as_str().filter(|name| !name.is_empty())?.to_owned();
            let display = item["displayName"]
                .as_str()
                .filter(|value| !value.is_empty())
                .unwrap_or(&name)
                .to_owned();
            Some((id, (name, display)))
        })
        .collect()
}

fn save_name_cache(app: &AppHandle, cache: &HashMap<u64, (String, String)>) {
    let Ok(path) = data_dir(app).map(|dir| dir.join("friend-names.json")) else { return };
    let value = Value::Object(
        cache
            .iter()
            .map(|(id, (name, display))| (id.to_string(), json!({"name": name, "displayName": display})))
            .collect(),
    );
    if let Ok(text) = serde_json::to_string(&value) {
        let _ = fs::write(&path, text);
    }
}

fn game_icons(client: &Client, cookie: &str, universes: &[u64]) -> HashMap<u64, String> {
    let mut map = HashMap::new();
    for chunk in universes.chunks(50) {
        let joined = chunk.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
        let Ok(response) = client
            .get(format!(
                "{THUMB_API}/v1/games/icons?universeIds={joined}&returnPolicy=PlaceHolder&size=150x150&format=Png&isCircular=false"
            ))
            .header(COOKIE, cookie)
            .send()
        else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let Ok(parsed) = response.json::<Value>() else { continue };
        for item in parsed["data"].as_array().into_iter().flatten() {
            if item["state"].as_str() != Some("Completed") {
                continue;
            }
            let (Some(id), Some(url)) = (item["targetId"].as_u64(), item["imageUrl"].as_str()) else {
                continue;
            };
            if url.starts_with("https://") {
                map.insert(id, url.to_owned());
            }
        }
    }
    map
}

/// The friends page lists up to 1,000 connections through the paginated
/// `friends/find` feed; the legacy list endpoint stops at 200.
fn friend_ids(client: &Client, cookie: &str, user_id: u64) -> Result<Vec<u64>, String> {
    match friend_ids_paged(client, cookie, user_id) {
        Ok(ids) => Ok(ids),
        Err(error) if error.contains("登录已失效") => Err(error),
        Err(error) => friend_ids_legacy(client, cookie, user_id).map_err(|_| error),
    }
}

fn friend_ids_paged(client: &Client, cookie: &str, user_id: u64) -> Result<Vec<u64>, String> {
    let mut ids: Vec<u64> = Vec::new();
    let mut seen: HashSet<u64> = HashSet::new();
    let mut cursor: Option<String> = None;
    for _ in 0..32 {
        let mut url = format!("{FRIENDS_API}/v1/users/{user_id}/friends/find?limit=50&userSort=2");
        if let Some(value) = &cursor {
            url.push_str("&cursor=");
            url.push_str(&encode_query(value));
        }
        let response = client.get(&url).header(COOKIE, cookie).send().map_err(network_error)?;
        let status = response.status().as_u16();
        if status == 401 {
            return Err("登录已失效，请重新登录 Roblox 账号".into());
        }
        if status != 200 {
            return Err(format!("获取好友列表失败（HTTP {status}）"));
        }
        let body: Value = response.json().map_err(|e| format!("无法解析好友列表：{e}"))?;
        for item in body["PageItems"].as_array().into_iter().flatten() {
            if let Some(id) = item["id"].as_u64().filter(|&id| id > 0) {
                if seen.insert(id) {
                    ids.push(id);
                }
            }
        }
        cursor = body["NextCursor"].as_str().filter(|value| !value.is_empty()).map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(ids)
}

fn friend_ids_legacy(client: &Client, cookie: &str, user_id: u64) -> Result<Vec<u64>, String> {
    let response = client
        .get(format!("{FRIENDS_API}/v1/users/{user_id}/friends?limit=200"))
        .header(COOKIE, cookie)
        .send()
        .map_err(network_error)?;
    let status = response.status().as_u16();
    if status == 401 {
        return Err("登录已失效，请重新登录 Roblox 账号".into());
    }
    if status != 200 {
        return Err(format!("获取好友列表失败（HTTP {status}）"));
    }
    let body: Value = response.json().map_err(|e| format!("无法解析好友列表：{e}"))?;
    Ok(body["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["id"].as_u64().filter(|&id| id > 0))
        .collect())
}

fn encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn friends_snapshot(app: &AppHandle, refresh: bool) -> Result<FriendsSnapshot, String> {
    let account = load_account(app).ok_or_else(|| "请先登录 Roblox 账号".to_string())?;
    if !refresh {
        if let Some(cached) = load_friends_cache(app, &account) {
            return Ok(cached);
        }
    }
    let client = client()?;
    let cookie = account.cookie.as_str();
    let ids = match friend_ids(&client, cookie, account.user_id) {
        Ok(ids) => ids,
        Err(error) => {
            if error.contains("登录已失效") {
                let _ = forget_account(app);
            }
            return Err(error);
        }
    };
    let mut names = load_name_cache(app);
    let missing: Vec<u64> = ids.iter().copied().filter(|id| !names.contains_key(id)).collect();
    if !missing.is_empty() {
        let fetched = user_names(&client, cookie, &missing);
        if !fetched.is_empty() {
            names.extend(fetched);
            save_name_cache(app, &names);
        }
    }
    let friends: Vec<(u64, String, String)> = ids
        .iter()
        .map(|&id| {
            let (name, display_name) = names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| (format!("user{id}"), format!("user{id}")));
            (id, name, display_name)
        })
        .collect();
    let presences = presence(&client, cookie, &ids);
    let mut universes: Vec<u64> = presences.values().filter_map(|item| item.universe_id).collect();
    universes.sort_unstable();
    universes.dedup();
    let games = game_names(&client, cookie, &universes);
    let icons = game_icons(&client, cookie, &universes);
    let images = avatars(&client, &ids);
    let pinned = pinned_friends(app);
    let cards = friends
        .into_iter()
        .map(|(id, name, display_name)| {
            let state = presences.get(&id).cloned().unwrap_or_default();
            let game_name = state
                .universe_id
                .and_then(|universe| games.get(&universe).cloned())
                .unwrap_or_else(|| state.last_location.clone());
            let game_icon = if state.presence_type == 2 {
                state
                    .universe_id
                    .and_then(|universe| icons.get(&universe).cloned())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            FriendCard {
                user_id: id,
                name,
                display_name,
                avatar_url: images.get(&id).cloned().unwrap_or_default(),
                presence_type: state.presence_type,
                place_id: state.place_id,
                root_place_id: state.root_place_id,
                universe_id: state.universe_id,
                game_id: state.game_id,
                game_name,
                game_icon,
                last_online: state.last_online,
            }
        })
        .collect();
    let snapshot = FriendsSnapshot {
        profile: profile_for(&client, &account),
        friends: cards,
        pinned,
        updated_at: Utc::now().to_rfc3339(),
    };
    save_friends_cache(app, &snapshot);
    Ok(snapshot)
}

pub(crate) fn set_friend_pinned(app: &AppHandle, user_id: u64, pinned: bool) -> Result<Vec<u64>, String> {
    if user_id == 0 {
        return Err("好友 ID 无效".into());
    }
    let state = app.state::<RuntimeState>();
    let _guard = lock(&state.config);
    let mut config = read_config(app)?;
    let mut list: Vec<u64> = config["friendsPinned"]
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    if pinned {
        if !list.contains(&user_id) {
            list.push(user_id);
        }
    } else {
        list.retain(|id| *id != user_id);
    }
    list.truncate(200);
    config["friendsPinned"] = json!(list);
    config["updatedAt"] = json!(Utc::now().to_rfc3339());
    write_config(app, &config)?;
    Ok(list)
}

/// Incoming friend requests (`GET /v1/my/friends/requests`, the endpoint the
/// Roblox web app uses; `/v1/users/{id}/friend-requests` no longer exists).
pub(crate) fn friend_requests(app: &AppHandle) -> Result<Vec<FriendRequest>, String> {
    let account = load_account(app).ok_or_else(|| "请先登录 Roblox 账号".to_string())?;
    let client = client()?;
    let response = client
        .get(format!("{FRIENDS_API}/v1/my/friends/requests?limit=50"))
        .header(COOKIE, &account.cookie)
        .header(ACCEPT, "application/json")
        .send()
        .map_err(network_error)?;
    let status = response.status().as_u16();
    let parsed: Value = response.json().unwrap_or(Value::Null);
    if status == 403 {
        let message = parsed["message"].as_str().unwrap_or_default();
        return Err(if message.contains("unavailable in your country") {
            "Roblox 好友请求接口在当前网络/地区不可用".into()
        } else {
            format!("获取好友请求失败（HTTP {status}）")
        });
    }
    if status != 200 {
        let message = parsed["errors"][0]["message"].as_str().unwrap_or_default();
        return Err(if message.is_empty() {
            format!("获取好友请求失败（HTTP {status}）")
        } else {
            format!("获取好友请求失败：{message}")
        });
    }
    let mut requests = Vec::new();
    let mut ids = Vec::new();
    for item in parsed["data"].as_array().into_iter().flatten() {
        let info = &item["friendRequest"];
        // The top-level fields describe the sender; `friendRequest.senderId`
        // is authoritative for accept/decline.
        let user_id = info["senderId"].as_u64().or_else(|| item["id"].as_u64()).unwrap_or(0);
        if user_id == 0 {
            continue;
        }
        let name = item["name"].as_str().unwrap_or_default().to_owned();
        let display_name = item["displayName"].as_str().filter(|value| !value.is_empty()).unwrap_or(&name).to_owned();
        requests.push(FriendRequest {
            user_id,
            name,
            display_name,
            avatar_url: String::new(),
            sent_at: info["sentAt"].as_str().unwrap_or_default().to_owned(),
        });
        ids.push(user_id);
    }
    if !ids.is_empty() {
        let images = avatars(&client, &ids);
        for request in &mut requests {
            request.avatar_url = images.get(&request.user_id).cloned().unwrap_or_default();
        }
    }
    Ok(requests)
}

/// Accepts or declines a friend request. Roblox wants an XSRF token on the
/// POST; the first 403 reply carries it in the `x-csrf-token` header.
pub(crate) fn respond_friend_request(app: &AppHandle, user_id: u64, accept: bool) -> Result<(), String> {
    if user_id == 0 {
        return Err("好友请求无效".into());
    }
    let account = load_account(app).ok_or_else(|| "请先登录 Roblox 账号".to_string())?;
    let client = client()?;
    let action = if accept { "accept-friend-request" } else { "decline-friend-request" };
    let url = format!("{FRIENDS_API}/v1/users/{user_id}/{action}");
    let mut token: Option<String> = None;
    for attempt in 0..2 {
        let mut request = client.post(&url).header(COOKIE, &account.cookie);
        if let Some(value) = &token {
            request = request.header("x-csrf-token", value);
        }
        let response = request.send().map_err(network_error)?;
        let status = response.status().as_u16();
        if status == 403 && attempt == 0 {
            token = response
                .headers()
                .get("x-csrf-token")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
                .filter(|value| !value.is_empty());
            if token.is_some() {
                continue;
            }
        }
        if status == 200 || status == 204 {
            // Accepting changes the friends list; drop the cache so it refreshes.
            remove_friends_cache(app);
            return Ok(());
        }
        let parsed: Value = response.json().unwrap_or(Value::Null);
        let message = parsed["errors"][0]["message"]
            .as_str()
            .or_else(|| parsed["message"].as_str())
            .unwrap_or_default();
        return Err(if message.is_empty() {
            format!("处理好友请求失败（HTTP {status}）")
        } else {
            format!("处理好友请求失败：{message}")
        });
    }
    Err("处理好友请求失败：缺少校验令牌".into())
}

/// Roblox private servers are joined with the server's access code; a plain
/// place + instance deep link is rejected ("no permission").
fn private_server_access_code(client: &Client, cookie: &str, place: u64, job: &str) -> Option<String> {
    let mut cursor = String::new();
    for _ in 0..8 {
        let mut url = format!("{GAMES_API}/v1/games/{place}/private-servers?limit=100&sortOrder=Desc");
        if !cursor.is_empty() {
            url.push_str("&cursor=");
            url.push_str(&encode_query(&cursor));
        }
        let response = client.get(&url).header(COOKIE, cookie).send().ok()?;
        if !response.status().is_success() {
            return None;
        }
        let parsed = response.json::<Value>().ok()?;
        for server in parsed["data"].as_array().into_iter().flatten() {
            if server["id"].as_str() == Some(job) {
                let code = server["accessCode"].as_str()?;
                if valid_access_code(code) {
                    return Some(code.to_owned());
                }
            }
        }
        cursor = parsed["nextPageCursor"].as_str().unwrap_or_default().to_owned();
        if cursor.is_empty() {
            return None;
        }
    }
    None
}

pub(crate) fn valid_access_code(code: &str) -> bool {
    (16..=64).contains(&code.len())
        && code.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Launches Player straight into the server a friend is playing in.
pub(crate) fn friend_join(app: &AppHandle, user_id: u64) -> Result<(), String> {
    let account = load_account(app).ok_or_else(|| "请先登录 Roblox 账号".to_string())?;
    let client = client()?;
    let states = presence(&client, &account.cookie, &[user_id]);
    let Some(state) = states.get(&user_id) else {
        return Err("无法获取该好友的在线状态".into());
    };
    if state.presence_type != 2 {
        return Err("该好友当前不在游戏中".into());
    }
    let place = state.place_id.ok_or_else(|| "无法获取该好友所在的服务器".to_string())?;
    let job = state.game_id.clone().filter(|job| valid_job_id(job));
    let access_code = job
        .as_deref()
        .and_then(|job| private_server_access_code(&client, &account.cookie, place, job));
    let config = read_config(app)?;
    let inner = app.clone();
    let state = app.state::<RuntimeState>();
    lock(&state.launch).begin()?;
    // The launch window lives inside the main window and only appears once the
    // main webview hears about the launch; bring it to the front and tell it
    // that a friend join is starting so it can open the launch window.
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    let _ = app.emit(
        "vstarstrap:launch-requested",
        json!({"mode": "player", "friend": true}),
    );
    let result = crate::start_launch(
        inner,
        LaunchRequest {
            mode: "player".into(),
            config,
            game_id: Some(place.to_string()),
            rejoin_job: None,
            rematch: false,
            from_protocol: false,
            job_id: job,
            access_code,
            safe: false,
        },
    );
    if result.is_err() {
        *lock(&state.launch) = super::Phase::Idle;
    }
    result
}

/// Roblox server instance ids are UUIDs; anything else joins the public place.
pub(crate) fn valid_job_id(job: &str) -> bool {
    (8..=64).contains(&job.len())
        && job.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Writes the signed-in account into the Roblox client cookie store so that
/// the Player and Studio downloaded by VStarstrap start signed in.
///
/// `%LOCALAPPDATA%\Roblox\LocalStorage\RobloxCookies.dat` is a JSON file with a
/// DPAPI (CurrentUser) protected cookie set, e.g.
/// `{"CookiesVersion":"1","CookiesData":"<base64>"}`; the plaintext is the
/// client's Netscape-style cookie list where `.ROBLOSECURITY` holds the
/// session. Roblox's own client rewrites this file on sign-out, so seeding it
/// right before a launch is the supported way to hand it a session.
pub(crate) fn seed_client_cookie(app: &AppHandle) -> Result<bool, String> {
    let Some(account) = load_account(app) else { return Ok(false) };
    let value = account
        .cookie
        .strip_prefix(".ROBLOSECURITY=")
        .map(str::trim)
        .unwrap_or_default();
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Ok(false);
    }
    seed_cookie_value(value)?;
    Ok(true)
}

#[cfg(windows)]
fn seed_cookie_value(value: &str) -> Result<(), String> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| "无法定位 Roblox 客户端数据目录".to_string())?;
    let dir = local.join("Roblox").join("LocalStorage");
    if !dir.is_dir() {
        std::fs::create_dir_all(&dir)
            .map_err(|error| format!("无法创建 Roblox 客户端数据目录：{error}"))?;
    }
    let path = dir.join("RobloxCookies.dat");
    let mut root: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({ "CookiesVersion": "1" }));
    let key = if root.get("CookiesData").is_some() {
        "CookiesData"
    } else if root.get("Cookies").is_some() {
        "Cookies"
    } else {
        "CookiesData"
    };
    let plain = match root.get(key).and_then(Value::as_str) {
        Some(encoded) => {
            let blob = STANDARD
                .decode(encoded)
                .map_err(|_| "Roblox 登录缓存已损坏，无法写入账号".to_string())?;
            Some(String::from_utf8_lossy(&dpapi::unprotect(&blob)?).into_owned())
        }
        None => None,
    };
    let updated = match plain {
        Some(text) => upsert_auth_cookie(&text, value),
        None => format!("#HttpOnly_.roblox.com\tTRUE\t/\tTRUE\t0\t.ROBLOSECURITY\t{value}\n"),
    };
    let blob = dpapi::protect(updated.as_bytes())?;
    if root.get("CookiesVersion").is_none() && root.get("Version").is_none() {
        root["CookiesVersion"] = json!("1");
    }
    root[key] = json!(STANDARD.encode(blob));
    let bytes = serde_json::to_vec(&root).map_err(|error| error.to_string())?;
    let temp = dir.join("RobloxCookies.vstarstrap.tmp");
    std::fs::write(&temp, bytes).map_err(|error| format!("写入 Roblox 登录缓存失败：{error}"))?;
    std::fs::rename(&temp, &path).map_err(|error| format!("写入 Roblox 登录缓存失败：{error}"))?;
    Ok(())
}

#[cfg(not(windows))]
fn seed_cookie_value(_value: &str) -> Result<(), String> {
    Err("仅 Windows 支持 Roblox 客户端自动登录".into())
}

/// Replaces the `.ROBLOSECURITY` value inside a Roblox cookie-set string,
/// keeping every other cookie (GuestData, rbxas, ...) untouched. The client
/// stores records separated by `; ` on a single line; a `\n` separated file is
/// also tolerated because the value always stops at `;`, space or newline.
fn upsert_auth_cookie(text: &str, value: &str) -> String {
    let marker = "\t.ROBLOSECURITY\t";
    if let Some(start) = text.find(marker) {
        let value_start = start + marker.len();
        let rest = &text[value_start..];
        let value_len = rest.find([';', ' ', '\n', '\r']).unwrap_or(rest.len());
        let mut out = String::with_capacity(text.len() + value.len());
        out.push_str(&text[..value_start]);
        out.push_str(value);
        out.push_str(&text[value_start + value_len..]);
        return out;
    }
    let mut out = text.to_string();
    if !out.is_empty() {
        if !out.ends_with(';') {
            out.push(';');
        }
        if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.push_str(&format!("#HttpOnly_.roblox.com\tTRUE\t/\tTRUE\t0\t.ROBLOSECURITY\t{value}"));
    out
}

#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    fn run(input: &[u8], protect: bool) -> Result<Vec<u8>, String> {
        let source = CRYPT_INTEGER_BLOB { cbData: input.len() as u32, pbData: input.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        // SAFETY: both calls only read `source` for the duration of the call and
        // write an allocated blob into `output`, which LocalFree releases below.
        let ok = unsafe {
            if protect {
                CryptProtectData(
                    &source,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &source,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            }
        };
        if ok == 0 || output.pbData.is_null() {
            let action = if protect { "加密" } else { "解密" };
            return Err(format!("{action} Roblox 登录缓存失败：{}", std::io::Error::last_os_error()));
        }
        let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
        unsafe { LocalFree(output.pbData as *mut core::ffi::c_void) };
        Ok(bytes)
    }

    pub(super) fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
        run(data, true)
    }

    pub(super) fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
        run(data, false)
    }
}

/// Runtime overrides for the notification switches, so toggles apply at once
/// instead of waiting for the next "save settings" click. `None` falls back to
/// the saved configuration.
static NOTIFY_PREFS: Mutex<Option<(bool, bool, bool, bool)>> = Mutex::new(None);

pub(crate) fn set_notify_prefs(notify: bool, game_only: bool, in_game_only: bool, pinned_only: bool) {
    *lock(&NOTIFY_PREFS) = Some((notify, game_only, in_game_only, pinned_only));
}

/// Re-reads the saved switches after the configuration was written.
pub(crate) fn sync_notify_prefs(app: &AppHandle) {
    *lock(&NOTIFY_PREFS) = Some(notify_prefs_from_config(app));
}

fn notify_prefs_from_config(app: &AppHandle) -> (bool, bool, bool, bool) {
    let Ok(config) = read_config(app) else { return (true, false, false, false) };
    (
        config["friendsNotify"].as_bool().unwrap_or(true),
        config["friendsNotifyGameOnly"].as_bool().unwrap_or(false),
        config["friendsNotifyInGameOnly"].as_bool().unwrap_or(false),
        config["friendsNotifyPinnedOnly"].as_bool().unwrap_or(false),
    )
}

fn notify_prefs(app: &AppHandle) -> (bool, bool, bool, bool) {
    let cached = *lock(&NOTIFY_PREFS);
    cached.unwrap_or_else(|| notify_prefs_from_config(app))
}

/// Watches friend presence in the background: raises the desktop toast /
/// in-game banner as friends come online or start playing, and pushes live
/// presence to the friends window while it is open. The polling interval
/// keeps the presence API well under its limit.
pub(crate) fn watch_notifications(app: AppHandle) {
    const POLL_IDLE: Duration = Duration::from_secs(20);
    const POLL_FRIENDS: Duration = Duration::from_secs(10);
    // (presence type, universe, place, server)
    type PresenceKey = (u8, Option<u64>, Option<u64>, Option<String>);
    let friends_open = |app: &AppHandle| {
        app.get_webview_window("friends")
            .and_then(|window| window.is_visible().ok())
            .unwrap_or(false)
    };
    let mut previous: HashMap<u64, PresenceKey> = HashMap::new();
    let mut last_user: u64 = 0;
    let mut announced = false;
    loop {
        let waiting = friends_open(&app);
        thread::sleep(if waiting { POLL_FRIENDS } else { POLL_IDLE });
        let waiting = friends_open(&app);
        if !waiting {
            announced = false;
        }
        let (notify, game_only, in_game_only, pinned_only) = notify_prefs(&app);
        if !notify && !waiting {
            previous.clear();
            continue;
        }
        let Some(account) = load_account(&app) else {
            previous.clear();
            last_user = 0;
            announced = false;
            continue;
        };
        if account.user_id != last_user {
            previous.clear();
            last_user = account.user_id;
        }
        let Ok(client) = client() else { continue };
        let cookie = account.cookie.as_str();
        let Ok(ids) = friend_ids(&client, cookie, account.user_id) else { continue };
        if ids.is_empty() {
            previous.clear();
            continue;
        }
        let presences = presence(&client, cookie, &ids);
        let mut events: Vec<(u64, bool, Option<u64>)> = Vec::new();
        for &id in &ids {
            let state = presences.get(&id);
            let kind = state.map(|s| s.presence_type).unwrap_or(0);
            let universe = state.and_then(|s| s.universe_id);
            if let Some(&(old, _, _, _)) = previous.get(&id) {
                let in_game = kind == 2;
                let online = kind >= 1;
                if in_game && old != 2 {
                    events.push((id, true, universe));
                } else if online && old < 1 {
                    events.push((id, false, None));
                }
            }
        }
        let next: HashMap<u64, PresenceKey> = ids
            .iter()
            .map(|&id| {
                let state = presences.get(&id);
                (
                    id,
                    (
                        state.map(|s| s.presence_type).unwrap_or(0),
                        state.and_then(|s| s.universe_id),
                        state.and_then(|s| s.place_id),
                        state.and_then(|s| s.game_id.clone()),
                    ),
                )
            })
            .collect();
        let changed = next != previous;
        previous = next;
        if waiting && (changed || !announced) {
            announced = true;
            if let Some(cached) = load_friends_cache(&app, &account) {
                let mut universes: Vec<u64> =
                    presences.values().filter_map(|state| state.universe_id).collect();
                universes.sort_unstable();
                universes.dedup();
                let (games, icons) = if universes.is_empty() {
                    (HashMap::new(), HashMap::new())
                } else {
                    (
                        game_names(&client, cookie, &universes),
                        game_icons(&client, cookie, &universes),
                    )
                };
                let friends = cached
                    .friends
                    .iter()
                    .map(|card| {
                        let state = presences.get(&card.user_id).cloned().unwrap_or_default();
                        let game_name = state
                            .universe_id
                            .and_then(|universe| games.get(&universe).cloned())
                            .unwrap_or_else(|| state.last_location.clone());
                        let game_icon = if state.presence_type == 2 {
                            state
                                .universe_id
                                .and_then(|universe| icons.get(&universe).cloned())
                                .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        FriendCard {
                            presence_type: state.presence_type,
                            place_id: state.place_id,
                            root_place_id: state.root_place_id,
                            universe_id: state.universe_id,
                            game_id: state.game_id,
                            game_name,
                            game_icon,
                            last_online: state.last_online,
                            ..card.clone()
                        }
                    })
                    .collect();
                let snapshot = FriendsSnapshot {
                    profile: cached.profile,
                    friends,
                    pinned: cached.pinned,
                    updated_at: Utc::now().to_rfc3339(),
                };
                save_friends_cache(&app, &snapshot);
                let _ = app.emit_to("friends", "vstarstrap:friends-presence", &snapshot);
            }
        }
        if events.is_empty() {
            continue;
        }
        if pinned_only {
            let pinned: Vec<u64> = read_config(&app)
                .ok()
                .and_then(|config| config["friendsPinned"].as_array().cloned())
                .map(|list| list.iter().filter_map(Value::as_u64).collect())
                .unwrap_or_default();
            events.retain(|(id, _, _)| pinned.contains(id));
        }
        if game_only {
            events.retain(|(_, game, _)| *game);
        }
        if events.is_empty() {
            continue;
        }
        let playing = activity::running(Target::Player.exe())
            .map(|list| !list.is_empty())
            .unwrap_or(false);
        if in_game_only && !playing {
            continue;
        }
        let event_ids: Vec<u64> = events.iter().map(|(id, _, _)| *id).collect();
        let names = user_names(&client, cookie, &event_ids);
        let avatars_map = avatars(&client, &event_ids);
        let mut universes: Vec<u64> = events.iter().filter_map(|(_, _, u)| *u).collect();
        universes.sort_unstable();
        universes.dedup();
        let games = game_names(&client, cookie, &universes);
        for (id, game, universe) in events {
            let (name, display) = names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| (format!("user{id}"), format!("user{id}")));
            let detail = if game {
                match universe.and_then(|value| games.get(&value).cloned()) {
                    Some(title) if !title.is_empty() => format!("正在玩 {title}"),
                    _ => "开始玩游戏".to_string(),
                }
            } else {
                format!("@{name}")
            };
            let title = if game {
                format!("{display} 开始游戏")
            } else {
                format!("{display} 上线了")
            };
            if playing {
                if crate::overlay::friend_online(&app, &display, &detail, game) {
                    continue;
                }
                // "In game only" must never fall back to a desktop toast when
                // the banner cannot be shown (game in background, overlay off…).
                if in_game_only {
                    continue;
                }
            }
            crate::notice::toast(
                &app,
                json!({
                    "title": title,
                    "detail": detail,
                    "badge": "好友",
                    "kind": if game { "game" } else { "online" },
                    "avatar": avatars_map.get(&id).cloned().unwrap_or_default(),
                }),
            );
        }
    }
}

/// Lays out the same notification the watcher would send, for the settings
/// preview button.
pub(crate) fn preview_notification(app: &AppHandle) -> Result<(), String> {
    let playing = activity::running(Target::Player.exe())
        .map(|list| !list.is_empty())
        .unwrap_or(false);
    let (_, _, in_game_only, _) = notify_prefs(app);
    if in_game_only && !playing {
        return Err("当前设置为仅在游戏内提示，且没有正在运行的 Roblox Player".into());
    }
    if playing && crate::overlay::friend_online(app, "示例好友", "正在玩 KILLSTREAK", true) {
        return Ok(());
    }
    if in_game_only {
        return Err("游戏内横幅当前不可用：请先将 Roblox Player 切到前台并开启叠加层".into());
    }
    crate::notice::toast(
        app,
        json!({
            "title": "示例好友 开始游戏",
            "detail": "正在玩 KILLSTREAK",
            "badge": "好友",
            "kind": "game",
            "avatar": "",
        }),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::upsert_auth_cookie;

    #[test]
    fn replaces_existing_auth_cookie_and_keeps_others() {
        let text = "#HttpOnly_.roblox.com\tTRUE\t/\tTRUE\t0\t.ROBLOSECURITY\tOLD; #HttpOnly_.roblox.com\tTRUE\t/\tFALSE\t0\tGuestData\tUserID=-1; #HttpOnly_.roblox.com\tTRUE\t/\tTRUE\t0\trbxas\tX";
        let updated = upsert_auth_cookie(text, "NEW");
        assert!(updated.contains(".ROBLOSECURITY\tNEW; #HttpOnly_"));
        assert!(!updated.contains("OLD"));
        assert!(updated.contains("GuestData\tUserID=-1;"));
        assert!(updated.contains("rbxas\tX"));
    }

    #[test]
    fn appends_auth_cookie_when_missing() {
        let text = "#HttpOnly_.roblox.com\tTRUE\t/\tFALSE\t0\tGuestData\tUserID=-1;";
        let updated = upsert_auth_cookie(text, "NEW");
        assert!(updated.starts_with("#HttpOnly_.roblox.com\tTRUE\t/\tFALSE\t0\tGuestData\tUserID=-1; "));
        assert!(updated.ends_with(".ROBLOSECURITY\tNEW"));
        let fresh = upsert_auth_cookie("", "NEW");
        assert_eq!(fresh, "#HttpOnly_.roblox.com\tTRUE\t/\tTRUE\t0\t.ROBLOSECURITY\tNEW");
    }
}
