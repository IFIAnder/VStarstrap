//! Public Roblox metadata only. No cookies, login or requests to Discord's web API.
use super::{lookup, Client, Duration, Instant, Value};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{collections::VecDeque, io::Read, sync::mpsc, thread};

#[derive(Clone, Debug)]
pub(super) struct Details {
    pub title: String,
    pub creator: Option<String>,
    pub root_place: Option<u64>,
}

fn text(value: &Value) -> Option<String> {
    let clean: String = value
        .as_str()?
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(96)
        .collect();
    (!clean.is_empty()).then_some(clean)
}

fn universe_details(get: &impl Fn(String) -> Option<Value>, id: u64) -> Option<Details> {
    // The games endpoint is region-dependent. The public universe endpoint also
    // returns the experience name (not the name of the current sub-place).
    if let Some(item) = get(format!("https://develop.roblox.com/v1/universes/{id}")) {
        if item["id"] == id {
            if let Some(title) = text(&item["name"]) {
                return Some(Details {
                    title,
                    creator: text(&item["creatorName"]),
                    root_place: item["rootPlaceId"].as_u64().filter(|&id| id != 0),
                });
            }
        }
    }
    let games = get(format!(
        "https://games.roblox.com/v1/games?universeIds={id}"
    ))?;
    let item = games["data"]
        .as_array()?
        .iter()
        .find(|item| item["id"] == id)?;
    Some(Details {
        title: text(&item["name"])?,
        creator: text(&item["creator"]["name"]),
        root_place: item["rootPlaceId"].as_u64().filter(|&id| id != 0),
    })
}

fn place_details(get: &impl Fn(String) -> Option<Value>, place: u64) -> Option<Details> {
    let item = get(format!(
        "https://economy.roblox.com/v2/assets/{place}/details"
    ))?;
    if item["AssetId"] != place || item["AssetTypeId"] != 9 {
        return None;
    }
    Some(Details {
        title: text(&item["Name"])?,
        creator: text(&item["Creator"]["Name"]),
        root_place: None,
    })
}

fn icon(response: &Value, target: u64) -> Option<String> {
    let item = response["data"]
        .as_array()?
        .iter()
        .find(|item| item["targetId"] == target)?;
    if item["state"] != "Completed" {
        return None;
    }
    let url = reqwest::Url::parse(item["imageUrl"].as_str()?).ok()?;
    // Both Discord and the launcher only use validated, public CDN images.
    if url.scheme() != "https"
        || !url.host_str()?.ends_with(".rbxcdn.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.as_str().len() > 256
    {
        return None;
    }
    Some(url.to_string())
}

fn universe_for_place(get: &impl Fn(String) -> Option<Value>, place: u64) -> Option<u64> {
    let response = get(format!(
        "https://apis.roblox.com/universes/v1/places/{place}/universe"
    ))?;
    response["universeId"].as_u64().filter(|&id| id != 0)
}

fn game_icon(
    get: &impl Fn(String) -> Option<Value>,
    universe: Option<u64>,
    place: u64,
    size: u16,
) -> Option<String> {
    let thumbnail = |path: &str, id: u64| {
        let response = get(format!("https://thumbnails.roblox.com/v1/{path}={id}&returnPolicy=PlaceHolder&size={size}x{size}&format=Png&isCircular=false"))?;
        icon(&response, id)
    };
    match universe {
        Some(id) => thumbnail("games/icons?universeIds", id),
        None => thumbnail("places/gameicons?placeIds", place),
    }
}

// Place-specific thumbnails often contain the default Roblox placeholder for
// sub-places. Resolve the parent experience even when Discord is turned off.
pub(super) fn history_icon(http: &Client, place: u64) -> Option<String> {
    let get = |url| lookup(http, url);
    let universe = universe_for_place(&get, place);
    let url = game_icon(&get, universe, place, 150)?;
    let response = http.get(url).send().ok()?.error_for_status().ok()?;
    if !response.status().is_success() {
        return None;
    }
    // Keep the WebView's self/data-only image policy. No files or image bytes
    // are added to the user's settings, and redirects are disabled on this client.
    const LIMIT: u64 = 192 * 1024;
    let mut png = Vec::new();
    response.take(LIMIT + 1).read_to_end(&mut png).ok()?;
    if png.len() as u64 > LIMIT
        || !png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || png.get(16..24)? != [0, 0, 0, 150, 0, 0, 0, 150]
    {
        return None;
    }
    Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

// A sub-place fallback must never become the title of another map.
struct Cached {
    id: u64,
    fetched: Instant,
    details: Details,
    icon: Option<String>,
}

#[derive(Default)]
pub(super) struct Catalog(VecDeque<Cached>);

impl Catalog {
    pub fn start(&self, place: u64, universe: Option<u64>) -> Experience {
        let cached = self.0.iter().find(|item| {
            Some(item.id) == universe && item.fetched.elapsed() < Duration::from_secs(15 * 60)
        });
        Experience {
            place,
            universe,
            details: cached.map(|item| item.details.clone()),
            icon: cached.and_then(|item| item.icon.clone()),
            place_name: None,
            pending: None,
            retry: Instant::now(),
            attempts: 0,
            place_fallback: false,
            discord_enabled: false,
        }
    }
}

enum Update {
    Universe(u64),
    Details(Details),
    Place(Details),
    PlaceName(String),
    Icon(String),
}

pub(super) struct Experience {
    place: u64,
    universe: Option<u64>,
    pub details: Option<Details>,
    pub icon: Option<String>,
    place_name: Option<String>,
    pending: Option<mpsc::Receiver<Update>>,
    retry: Instant,
    attempts: usize,
    place_fallback: bool,
    discord_enabled: bool,
}

impl Experience {
    pub fn title(&self) -> &str {
        self.details
            .as_ref()
            .map_or("Roblox 体验", |info| &info.title)
    }

    /// Universe (experience) the current place belongs to, when known.
    pub fn universe(&self) -> Option<u64> {
        self.universe
    }

    /// The start place of the universe; used to tell the main scene from sub-places.
    pub fn root_place(&self) -> Option<u64> {
        self.details.as_ref().and_then(|info| info.root_place)
    }

    /// Name of the current place itself; sub-places use this as their scene name.
    pub fn place_name(&self) -> Option<&str> {
        self.place_name.as_deref()
    }

    // Each session owns its receiver. Leaving or teleporting drops it, so late
    // HTTP responses can neither change the new activity nor repopulate history.
    pub fn poll(&mut self, http: &Client, catalog: &mut Catalog, discord: bool) {
        const BACKOFF: [u64; 3] = [2, 8, 30];
        if discord && !self.discord_enabled {
            // Enabling RPC mid-session must work even after a previous outage.
            self.attempts = usize::from(self.pending.is_some());
            self.retry = Instant::now();
        }
        self.discord_enabled = discord;
        if let Some(pending) = &self.pending {
            loop {
                match pending.try_recv() {
                    Ok(Update::Universe(id)) => {
                        // A previous attempt may only have found a place-specific image.
                        if self.universe.is_none() {
                            self.icon = None;
                        }
                        self.universe = Some(id);
                    }
                    Ok(Update::Details(details)) => {
                        self.details = Some(details);
                        self.place_fallback = false;
                    }
                    Ok(Update::Place(details)) => {
                        self.details = Some(details);
                        self.place_fallback = true;
                    }
                    Ok(Update::Icon(url)) => self.icon = Some(url),
                    Ok(Update::PlaceName(name)) => self.place_name = Some(name),
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => break,
                }
            }
            self.pending = None;
            if let (Some(id), Some(details)) = (self.universe, &self.details) {
                if !self.place_fallback {
                    catalog.0.retain(|item| item.id != id);
                    catalog.0.push_front(Cached {
                        id,
                        fetched: Instant::now(),
                        details: details.clone(),
                        icon: self.icon.clone(),
                    });
                    catalog.0.truncate(24);
                }
            }
            if self.details.is_some() && !self.place_fallback && (!discord || self.icon.is_some()) {
                self.attempts = 0;
                self.retry = Instant::now();
            } else if let Some(&delay) = BACKOFF.get(self.attempts - 1) {
                self.retry = Instant::now() + Duration::from_secs(delay);
            }
        }
        let need_details = self.details.is_none() || self.place_fallback;
        let need_icon = discord && (self.icon.is_none() || self.universe.is_none());
        let need_name = self.place_name.is_none();
        if (!need_details && !need_icon && !need_name)
            || self.attempts > BACKOFF.len()
            || Instant::now() < self.retry
        {
            return;
        }
        self.request(http.clone(), need_details, need_icon, need_name);
    }

    fn request(&mut self, http: Client, need_details: bool, need_icon: bool, need_name: bool) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.attempts += 1;
        let (place, universe) = (self.place, self.universe);
        let need_fallback = self.details.is_none();
        thread::spawn(move || {
            let get = |url| lookup(&http, url);
            let universe = universe.or_else(|| universe_for_place(&get, place));
            if let Some(id) = universe {
                if tx.send(Update::Universe(id)).is_err() {
                    return;
                }
            }
            thread::scope(|scope| {
                if need_name {
                    scope.spawn(|| {
                        if let Some(details) = place_details(&get, place) {
                            let _ = tx.send(Update::PlaceName(details.title));
                        }
                    });
                }
                if need_icon {
                    scope.spawn(|| {
                        if let Some(url) = game_icon(&get, universe, place, 512) {
                            let _ = tx.send(Update::Icon(url));
                        }
                    });
                }
                if need_details {
                    if let Some(details) = universe.and_then(|id| universe_details(&get, id)) {
                        let _ = tx.send(Update::Details(details));
                    } else if need_fallback {
                        if let Some(details) = place_details(&get, place) {
                            let _ = tx.send(Update::Place(details));
                        }
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prefer_universe_over_subplace_and_support_both_schemas() {
        let primary = |url: String| {
            assert_eq!(url, "https://develop.roblox.com/v1/universes/10112019404");
            Some(
                json!({"id": 10112019404u64, "name": " KILLSTREAK ", "creatorName": "Legionary Studio", "rootPlaceId": 90184287580174u64}),
            )
        };
        let game = universe_details(&primary, 10112019404).unwrap();
        assert_eq!(game.title, "KILLSTREAK");
        assert_eq!(game.creator.as_deref(), Some("Legionary Studio"));
        assert_eq!(game.root_place, Some(90184287580174));
        let fallback = |url: String| {
            url.starts_with("https://games.").then(|| json!({
                "data": [{"id": 2, "name": "Wrong"}, {"id": 1, "name": "DOORS", "creator": {"name": "LSPLASH"}, "rootPlaceId": 6516141723u64}]
            }))
        };
        assert_eq!(universe_details(&fallback, 1).unwrap().title, "DOORS");
        assert_eq!(universe_details(&fallback, 1).unwrap().root_place, Some(6516141723));
        assert!(universe_details(&fallback, 3).is_none());
        let place = |_| Some(json!({"AssetId": 10, "AssetTypeId": 9, "Name": "Subplace"}));
        assert_eq!(place_details(&place, 10).unwrap().title, "Subplace");
        assert_eq!(place_details(&place, 10).unwrap().root_place, None);
        assert!(place_details(&place, 11).is_none());
    }

    #[test]
    fn only_accept_completed_matching_roblox_images() {
        let thumbnail = |state: &str, url: &str| json!({"data":[{"targetId":1, "state":state, "imageUrl":url}]});
        let url = "https://tr.rbxcdn.com/cover";
        assert_eq!(icon(&thumbnail("Completed", url), 1).as_deref(), Some(url));
        assert!(icon(&thumbnail("Pending", url), 1).is_none());
        assert!(icon(&thumbnail("Completed", url), 2).is_none());
        for other in [
            "http://tr.rbxcdn.com/a",
            "https://notrbxcdn.com/a",
            "https://tr.rbxcdn.com.example.com/a",
        ] {
            assert!(icon(&thumbnail("Completed", other), 1).is_none());
        }
    }

    #[test]
    fn cache_does_not_cross_universes_or_store_subplace_names() {
        let http = super::super::activity_client().unwrap();
        let mut catalog = Catalog::default();
        let mut session = catalog.start(1, Some(99));
        let details = Details {
            title: "Example".into(),
            creator: None,
            root_place: None,
        };
        let (tx, rx) = mpsc::channel();
        session.pending = Some(rx);
        session.attempts = 1;
        tx.send(Update::Place(details.clone())).unwrap();
        tx.send(Update::Icon("https://tr.rbxcdn.com/example".into()))
            .unwrap();
        drop(tx);
        session.poll(&http, &mut catalog, true);
        assert!(catalog.start(2, Some(99)).details.is_none());
        assert!(session.retry > Instant::now());
        let (tx, rx) = mpsc::channel();
        session.pending = Some(rx);
        tx.send(Update::Details(details)).unwrap();
        drop(tx);
        session.poll(&http, &mut catalog, true);
        assert_eq!(catalog.start(2, Some(99)).title(), "Example");
        assert!(catalog.start(2, Some(100)).details.is_none());
    }

    #[test]
    #[ignore = "uses public Roblox thumbnail APIs without Discord or login"]
    fn live_history_artwork_for_subplace_and_root() {
        let http = super::super::activity_client().unwrap();
        for place in [105401128498345, 6516141723] {
            let src = history_icon(&http, place).expect("missing history artwork");
            let png = STANDARD
                .decode(src.strip_prefix("data:image/png;base64,").unwrap())
                .unwrap();
            assert!(png.len() > 1024);
            eprintln!("place {place}: {} bytes", png.len());
        }
    }

    #[test]
    #[ignore = "uses public Roblox APIs, no Discord connection"]
    fn live_subplace_to_discord_card() {
        let http = super::super::activity_client().unwrap();
        let mut catalog = Catalog::default();
        let mut game = catalog.start(105401128498345, None);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(35) {
            game.poll(&http, &mut catalog, true);
            if !catalog.0.is_empty() && game.icon.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(game.universe, Some(10112019404));
        assert!(!game.place_fallback);
        let info = game.details.as_ref().expect("missing experience metadata");
        let url = game.icon.as_deref().expect("missing thumbnail");
        let card =
            crate::discord::activity(&info.title, info.creator.as_deref(), Some(url), 123, None);
        println!("Public metadata in {:?}: {}", start.elapsed(), card);
        assert!(http.get(url).send().unwrap().status().is_success());
        assert!(info.creator.is_some());
        assert!(http
            .get(card["assets"]["small_image"].as_str().unwrap())
            .send()
            .unwrap()
            .status()
            .is_success());
        assert_eq!(
            catalog.start(90184287580174, game.universe).title(),
            info.title
        );
    }
}
