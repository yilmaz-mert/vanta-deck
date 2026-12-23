//! Cover / hero / logo of a game without any key: from Steam, then from the
//! Xbox store. Used for what SteamGridDB has not (or when no key is stored).
//!
//! # Interface
//! - [`StoreArt::picture`] gives the bytes of one picture (a logo already
//!   trimmed), or `None` when neither store has it. What a store said about the game is asked
//!   once and kept for the other slots.
//! - [`Shops`] is the network seam: [`ShopWeb`] in the app, a fake in tests.
//!
//! A game is found by name with the rule of the patch notes
//! ([`pick_named`](super::news::pick_named)): the same name, or the name plus
//! edition words. A wrong picture is worse than none, so nothing looser.
//!
//! Every address is on a fixed host; no answer can lead to another one
//! (paths and ids in the answers are checked, redirects are not followed).

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use super::artwork::{is_picture, trim_logo};
use super::model::ArtworkKind;
use super::news::{EDITION_SUFFIXES, manifest_app_id, pick_edition, pick_exact, pick_named};
use crate::core::error::{AppError, AppResult};
use crate::core::net::{self, NetError, Validators};
use crate::core::steam_pictures::{Assets, STORE_ITEMS, STORE_SEARCH, assets_query, classic, hashed, parse_assets, parse_search};
use crate::core::title::normalize_title;

pub(super) const XBOX_SEARCH: &str = "https://displaycatalog.mp.microsoft.com/v7.0/productFamilies/autosuggest";
const XBOX_PRODUCTS: &str = "https://displaycatalog.mp.microsoft.com/v7.0/products";
const XBOX_IMAGES: &str = "//store-images.s-microsoft.com/image/";
/// More words of an edition's name, taken off (and at the Xbox store: let
/// through) next to [`EDITION_SUFFIXES`].
const MORE_EDITIONS: &[&str] = &["standard", "premium", "digital", "gold"];
/// "Minecraft: Java & Bedrock Edition for PC".
const MINECRAFT_EDITIONS: &[&str] = &["java", "bedrock"];

/// What the Xbox store appends to a game's name: an edition or what it runs
/// on. A number only as part of the latter, so `Mortal Kombat 11` is never an
/// edition of `Mortal Kombat`.
pub(super) fn xbox_appends(previous: &str, word: &str) -> bool {
    match word {
        "for" | "windows" | "pc" | "xbox" | "and" => true,
        "one" | "series" => previous == "xbox",
        "x" => previous == "series",
        "s" => previous == "x",
        "10" => previous == "windows",
        "11" => matches!(previous, "windows" | "10"),
        other => MORE_EDITIONS.contains(&other) || MINECRAFT_EDITIONS.contains(&other),
    }
}

const MAX_ANSWER_BYTES: usize = 2 * 1024 * 1024;
const MAX_PICTURE_BYTES: usize = 25 * 1024 * 1024;
/// Before each question, so a whole library stays a slow trickle.
const QUESTION_PACE: Duration = Duration::from_millis(350);

pub trait Shops {
    /// The body of a store's JSON answer.
    async fn answer(&self, address: &str, query: &[(&str, &str)]) -> AppResult<Vec<u8>>;
    /// A picture file; `None`: there is none at `url`.
    async fn picture(&self, url: &str) -> AppResult<Option<Vec<u8>>>;
}

#[derive(Clone)]
pub struct ShopWeb {
    http: reqwest::Client,
}

impl ShopWeb {
    pub fn new() -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self { http })
    }
}

impl Shops for ShopWeb {
    async fn answer(&self, address: &str, query: &[(&str, &str)]) -> AppResult<Vec<u8>> {
        tokio::time::sleep(QUESTION_PACE).await;
        let url = reqwest::Url::parse_with_params(address, query).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        let fetched = net::fetch(&self.http, url.as_str(), MAX_ANSWER_BYTES, &Validators::default()).await?;
        Ok(fetched.body.unwrap_or_default())
    }

    async fn picture(&self, url: &str) -> AppResult<Option<Vec<u8>>> {
        match net::fetch(&self.http, url, MAX_PICTURE_BYTES, &Validators::default()).await {
            Ok(fetched) => Ok(fetched.body),
            Err(AppError::Net(NetError::Status(404))) => Ok(None),
            Err(err) => Err(err),
        }
    }
}

/// What a store said about the game, asked at most once.
enum Asked<T> {
    NotYet,
    /// It gave no answer: not asked again for this game's other slots.
    Failed,
    Answered(T),
}

/// One game's pictures at the stores.
pub struct StoreArt<'a, W> {
    web: &'a W,
    title: &'a str,
    /// Cloud Save's list of games, for one Steam no longer lists.
    index: &'a Path,
    steam: Asked<Option<u32>>,
    steam_assets: Asked<Assets>,
    xbox: Asked<XboxPictures>,
}

impl<'a, W: Shops> StoreArt<'a, W> {
    /// `app_id`: the game's Steam id when Steam's own files on this PC say it.
    pub fn new(web: &'a W, title: &'a str, app_id: Option<u32>, index: &'a Path) -> Self {
        let steam = if app_id.is_some() { Asked::Answered(app_id) } else { Asked::NotYet };
        Self { web, title, index, steam, steam_assets: Asked::NotYet, xbox: Asked::NotYet }
    }

    /// The game's `kind` from the first store that has it. An error: no store
    /// had it, and one of them could not be asked.
    pub async fn picture(&mut self, kind: ArtworkKind) -> AppResult<Option<Vec<u8>>> {
        let from_steam = self.steam_picture(kind).await;
        if let Ok(Some(bytes)) = from_steam {
            return Ok(Some(bytes));
        }
        let from_xbox = self.xbox_picture(kind).await?;
        if from_xbox.is_some() { Ok(from_xbox) } else { from_steam }
    }

    async fn steam_picture(&mut self, kind: ArtworkKind) -> AppResult<Option<Vec<u8>>> {
        let app_id = match &self.steam {
            Asked::Answered(app_id) => *app_id,
            Asked::Failed => return Err(no_answer("Steam")),
            Asked::NotYet => {
                let found = self.find_on_steam().await;
                self.steam = found.as_ref().map_or(Asked::Failed, |app_id| Asked::Answered(*app_id));
                found?
            }
        };
        let Some(app_id) = app_id else { return Ok(None) };
        let files: &[&str] = match kind {
            ArtworkKind::Cover => &["library_600x900_2x.jpg", "library_600x900.jpg"],
            ArtworkKind::Hero => &["library_hero.jpg"],
            ArtworkKind::Logo => &["logo_2x.png", "logo.png"],
        };
        let urls = files.iter().map(|file| classic(app_id, file)).collect();
        if kind == ArtworkKind::Logo {
            return self.first_logo_of(urls).await;
        }
        let found = self.first_of(urls).await?;
        if found.is_some() {
            return Ok(found);
        }
        let assets = match &self.steam_assets {
            Asked::Answered(assets) => assets.clone(),
            Asked::Failed => return Err(no_answer("Steam")),
            Asked::NotYet => {
                let answer = self.web.answer(STORE_ITEMS, &[("input_json", &assets_query(app_id))]).await;
                let assets = answer.and_then(|body| parse_assets(&body));
                self.steam_assets = assets.as_ref().map_or(Asked::Failed, |assets| Asked::Answered(assets.clone()));
                assets?
            }
        };
        let files = match kind {
            ArtworkKind::Hero => vec![assets.library_hero],
            _ => vec![assets.library_capsule_2x, assets.library_capsule],
        };
        self.first_of(files.into_iter().flatten().map(|file| hashed(app_id, &file)).collect()).await
    }

    /// The app id by name; a folder called "… Edition" is also looked for
    /// without those words. Cloud Save's list is asked after the store's exact
    /// name: it gives a bare name to the older of two games ("Dead Space",
    /// "Prey"), the store to the one it sells by that name today. But before an
    /// edition: "Crysis" is not "Crysis Remastered", though only that is on sale.
    async fn find_on_steam(&self) -> AppResult<Option<u32>> {
        for name in std::iter::once(self.title.to_owned()).chain(without_edition(self.title)) {
            let body = self.web.answer(STORE_SEARCH, &[("term", &name), ("l", "english"), ("cc", "US")]).await?;
            let apps = parse_search(&body)?;
            let apps = apps.iter().map(|(id, name)| (*id, name.as_str()));
            if let Some(id) = pick_exact(&name, apps.clone()) {
                return Ok(Some(id));
            }
            let (index, title) = (self.index.to_owned(), name.clone());
            // By the title only: the folder may still have an old name.
            let listed = tauri::async_runtime::spawn_blocking(move || manifest_app_id(&index, &title, Path::new(""))).await?;
            if let Some(id) = listed.or_else(|| pick_edition(&name, apps, |_, _| false)) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    async fn xbox_picture(&mut self, kind: ArtworkKind) -> AppResult<Option<Vec<u8>>> {
        if kind == ArtworkKind::Logo {
            return Ok(None); // its "logo" is a square tile, not a see-through name
        }
        let pictures = match &self.xbox {
            Asked::Answered(pictures) => pictures.clone(),
            Asked::Failed => return Err(no_answer("Xbox")),
            Asked::NotYet => {
                let found = self.find_on_xbox().await;
                self.xbox = found.as_ref().map_or(Asked::Failed, |pictures| Asked::Answered(pictures.clone()));
                found?
            }
        };
        let url = match kind {
            ArtworkKind::Cover => pictures.cover.map(|image| format!("https:{image}?w=600&h=900&q=90")),
            _ => pictures.hero.map(|image| format!("https:{image}?w=1920&q=90")),
        };
        self.first_of(url.into_iter().collect()).await
    }

    async fn find_on_xbox(&self) -> AppResult<XboxPictures> {
        for name in std::iter::once(self.title.to_owned()).chain(without_edition(self.title)) {
            let query = [("market", "US"), ("languages", "en-US"), ("productFamilyNames", "Games"), ("query", name.as_str())];
            let games = parse_xbox_search(&self.web.answer(XBOX_SEARCH, &query).await?)?;
            if let Some(id) = pick_named(&name, games.iter().map(|(id, name)| (id, name.as_str())), xbox_appends) {
                let query = [("bigIds", id.as_str()), ("market", "US"), ("languages", "en-US")];
                return parse_xbox_pictures(&self.web.answer(XBOX_PRODUCTS, &query).await?);
            }
        }
        Ok(XboxPictures::default())
    }

    /// The first of `urls` that is a see-through logo, without the space around
    /// it. The large one may be a solid box where the small one is not. A logo
    /// has no hashed name in Steam's answer: these addresses are all there is.
    async fn first_logo_of(&self, urls: Vec<String>) -> AppResult<Option<Vec<u8>>> {
        for url in urls {
            let Some(bytes) = self.web.picture(&url).await? else { continue };
            let trimmed = tauri::async_runtime::spawn_blocking(move || trim_logo(&bytes)).await?;
            if let Ok(Some(logo)) = trimmed {
                return Ok(Some(logo));
            }
        }
        Ok(None)
    }

    /// The first of `urls` that exists and is a picture.
    async fn first_of(&self, urls: Vec<String>) -> AppResult<Option<Vec<u8>>> {
        for url in urls {
            if let Some(bytes) = self.web.picture(&url).await?.filter(|bytes| is_picture(bytes)) {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }
}

fn no_answer(store: &str) -> AppError {
    AppError::Remote(format!("{store} yanıt vermedi"))
}

/// "The Witcher 3 Game of the Year Edition" → "The Witcher 3". Only for a name
/// that ends by saying it is an edition: "The Final Cut" is a name.
pub(super) fn without_edition(title: &str) -> Option<String> {
    let mut words: Vec<&str> = title.split_whitespace().collect();
    if !words.last().is_some_and(|w| matches!(normalize_title(w).as_str(), "edition" | "goty")) {
        return None;
    }
    let is_edition = |w: &str| EDITION_SUFFIXES.contains(&w) || MORE_EDITIONS.contains(&w);
    // A lone "-" or ":" before them has an empty key.
    while words.last().map(|w| normalize_title(w)).is_some_and(|w| w.is_empty() || is_edition(&w)) {
        words.pop();
    }
    (!words.is_empty()).then(|| words.join(" "))
}

/// A game's picture addresses at the Xbox store, without the `https:` and a size.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct XboxPictures {
    cover: Option<String>,
    /// The wide picture without the game's name on it.
    hero: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxSearch {
    #[serde(default)]
    results: Vec<XboxFamily>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxFamily {
    #[serde(default)]
    products: Vec<XboxFound>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxFound {
    #[serde(default)]
    product_id: String,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "Type")]
    kind: String,
}

/// `(product id, name)` of the games in a search answer.
pub(super) fn parse_xbox_search(body: &[u8]) -> AppResult<Vec<(String, String)>> {
    let answer: XboxSearch = serde_json::from_slice(body).map_err(|_| no_answer("Xbox"))?;
    let is_id = |id: &str| !id.is_empty() && id.len() <= 20 && id.chars().all(|c| c.is_ascii_alphanumeric());
    let found = answer.results.into_iter().flat_map(|family| family.products);
    Ok(found.filter(|p| p.kind == "Game" && is_id(&p.product_id)).map(|p| (p.product_id, p.title)).collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxAnswer {
    #[serde(default)]
    products: Vec<XboxProduct>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxProduct {
    #[serde(default)]
    localized_properties: Vec<XboxListing>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxListing {
    #[serde(default)]
    images: Vec<XboxImage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxImage {
    #[serde(default)]
    image_purpose: String,
    #[serde(default)]
    uri: String,
}

fn parse_xbox_pictures(body: &[u8]) -> AppResult<XboxPictures> {
    let answer: XboxAnswer = serde_json::from_slice(body).map_err(|_| no_answer("Xbox"))?;
    let images: Vec<XboxImage> =
        answer.products.into_iter().flat_map(|p| p.localized_properties).flat_map(|listing| listing.images).collect();
    let of = |purpose: &str| images.iter().find(|i| i.image_purpose == purpose && is_xbox_image(&i.uri)).map(|i| i.uri.clone());
    Ok(XboxPictures { cover: of("Poster"), hero: of("SuperHeroArt") })
}

/// `//store-images.s-microsoft.com/image/<name>`, nothing that could change
/// the host or add to the address.
fn is_xbox_image(uri: &str) -> bool {
    uri.strip_prefix(XBOX_IMAGES)
        .is_some_and(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F'];

    /// Answers by what an address contains; everything else is an empty list
    /// or a missing file. An address in `down` fails. Keeps what was asked.
    #[derive(Default)]
    struct FakeShops {
        answers: Vec<(&'static str, String)>,
        pictures: Vec<&'static str>,
        down: Vec<&'static str>,
        asked: Mutex<Vec<String>>,
    }

    impl FakeShops {
        fn ask(&self, what: &str) -> AppResult<()> {
            if let Ok(mut asked) = self.asked.lock() {
                asked.push(what.into());
            }
            if self.down.iter().any(|d| what.contains(d)) { Err(NetError::Timeout.into()) } else { Ok(()) }
        }

        fn asked(&self, part: &str) -> usize {
            self.asked.lock().map(|a| a.iter().filter(|a| a.contains(part)).count()).unwrap_or_default()
        }
    }

    impl Shops for FakeShops {
        async fn answer(&self, address: &str, query: &[(&str, &str)]) -> AppResult<Vec<u8>> {
            let asked = format!("{address}?{query:?}");
            self.ask(&asked)?;
            let known = self.answers.iter().find(|(part, _)| asked.contains(part)).map(|(_, body)| body.clone());
            Ok(known.unwrap_or_else(|| r#"{"items":[],"response":{}}"#.into()).into_bytes())
        }

        async fn picture(&self, url: &str) -> AppResult<Option<Vec<u8>>> {
            self.ask(url)?;
            if !self.pictures.iter().any(|p| url.contains(p)) {
                return Ok(None);
            }
            let solid = url.contains("logo_2x");
            if solid || url.contains("logo") {
                // A box as the large logo, letters as the small one.
                let logo = image::RgbaImage::from_fn(40, 20, |x, _| image::Rgba([9, 9, 9, if solid || x % 4 < 2 { 255 } else { 0 }]));
                let mut png = std::io::Cursor::new(Vec::new());
                logo.write_to(&mut png, image::ImageFormat::Png)?;
                return Ok(Some(png.into_inner()));
            }
            Ok(Some(JPEG.into()))
        }
    }

    fn steam(apps: &[(u32, &str)]) -> String {
        let items: Vec<_> = apps.iter().map(|(id, name)| serde_json::json!({ "type": "app", "id": id, "name": name })).collect();
        serde_json::json!({ "items": items }).to_string()
    }

    fn xbox(games: &[(&str, &str)]) -> String {
        let products: Vec<_> = games.iter().map(|(id, name)| serde_json::json!({ "ProductId": id, "Title": name, "Type": "Game" })).collect();
        serde_json::json!({ "Results": [{ "Products": products }] }).to_string()
    }

    fn xbox_images() -> String {
        let image = |purpose: &str, name: &str| serde_json::json!({ "ImagePurpose": purpose, "Uri": format!("{XBOX_IMAGES}{name}") });
        let images = [image("Logo", "tile"), image("Poster", "apps.1.poster"), image("SuperHeroArt", "apps.1.wide")];
        serde_json::json!({ "Products": [{ "LocalizedProperties": [{ "Images": images }] }] }).to_string()
    }

    /// The address a found picture came from: the last one asked for.
    async fn source(art: &mut StoreArt<'_, FakeShops>, kind: ArtworkKind) -> AppResult<Option<String>> {
        let found = art.picture(kind).await?.is_some();
        Ok(art.web.asked.lock().ok().and_then(|asked| asked.last().cloned()).filter(|_| found))
    }

    #[tokio::test]
    async fn steam_gives_all_three_and_is_searched_once() -> AppResult<()> {
        let shops = FakeShops {
            answers: vec![("storesearch", steam(&[(5, "God of War Ragnarök Soundtrack"), (7, "God of War Ragnarök")]))],
            pictures: vec!["/7/library_600x900_2x.jpg", "/7/library_hero.jpg", "/7/logo_2x.png", "/7/logo.png"],
            ..FakeShops::default()
        };
        let mut art = StoreArt::new(&shops, "God of War Ragnarok", None, Path::new(""));
        assert!(source(&mut art, ArtworkKind::Cover).await?.is_some_and(|u| u.ends_with("/7/library_600x900_2x.jpg")));
        assert!(source(&mut art, ArtworkKind::Hero).await?.is_some_and(|u| u.ends_with("/7/library_hero.jpg")));
        assert!(source(&mut art, ArtworkKind::Logo).await?.is_some_and(|u| u.ends_with("/7/logo.png")), "the large one is a box");
        assert_eq!((shops.asked("storesearch"), shops.asked("microsoft")), (1, 0));
        Ok(())
    }

    #[tokio::test]
    async fn a_known_app_id_is_not_searched_and_hashed_pictures_are_found() -> AppResult<()> {
        let assets = r#"{"response":{"store_items":[{"assets":{"library_capsule":"ab12/library_capsule.jpg","library_hero":"cd34/library_hero.jpg"}}]}}"#;
        let shops = FakeShops {
            answers: vec![("GetItems", assets.into())],
            pictures: vec!["/9/ab12/library_capsule.jpg", "/9/cd34/library_hero.jpg"],
            ..FakeShops::default()
        };
        let mut art = StoreArt::new(&shops, "Whatever The Folder Says", Some(9), Path::new(""));
        assert!(source(&mut art, ArtworkKind::Cover).await?.is_some_and(|u| u.ends_with("/9/ab12/library_capsule.jpg")));
        assert!(source(&mut art, ArtworkKind::Hero).await?.is_some_and(|u| u.ends_with("/9/cd34/library_hero.jpg")));
        assert_eq!((shops.asked("storesearch"), shops.asked("GetItems")), (0, 1));
        Ok(())
    }

    /// Cloud Save's list calls the 2008 game "Dead Space", the store the 2023 one;
    /// the store sells only the remaster of "Crysis".
    #[tokio::test]
    async fn the_stores_own_name_goes_before_cloud_saves_list_and_that_before_an_edition() -> AppResult<()> {
        let index = std::env::temp_dir().join(format!("vanta-index-{}.json", uuid::Uuid::new_v4()));
        let games = [("Dead Space", 17470), ("Blur", 42640), ("Crysis", 17300)].map(|(name, id)| serde_json::json!({ "name": name, "steamId": id }));
        std::fs::write(&index, serde_json::json!({ "games": games }).to_string())?;
        let shops = FakeShops {
            answers: vec![
                ("Dead Space", steam(&[(1693980, "Dead Space"), (17470, "Dead Space (2008)")])),
                ("Crysis", steam(&[(1715130, "Crysis Remastered")])),
            ],
            pictures: vec!["library_600x900_2x"],
            ..FakeShops::default()
        };
        for (title, id) in [("Dead Space", "/1693980/"), ("Blur", "/42640/"), ("Crysis", "/17300/")] {
            let mut art = StoreArt::new(&shops, title, None, &index);
            assert!(source(&mut art, ArtworkKind::Cover).await?.is_some_and(|u| u.contains(id)), "{title}");
        }
        std::fs::remove_file(&index)?;
        Ok(())
    }

    /// Steam answers a game it does not sell with something that shares its words.
    #[tokio::test]
    async fn a_game_steam_does_not_sell_comes_from_xbox_and_borrows_nothing() -> AppResult<()> {
        let shops = FakeShops {
            answers: vec![
                ("storesearch", steam(&[(3, "Beat Saber - Monstercat Mixtape 2 - Alan Walker - \"Wake Up\"")])),
                ("autosuggest", xbox(&[("9MTH", "Alan Wake 2 Deluxe Upgrade"), ("9PNZ", "Alan Wake 2")])),
                ("9PNZ", xbox_images()),
            ],
            pictures: vec!["/3/", "store-images"],
            ..FakeShops::default()
        };
        let mut art = StoreArt::new(&shops, "Alan Wake 2", None, Path::new(""));
        let cover = source(&mut art, ArtworkKind::Cover).await?;
        assert_eq!(cover.as_deref(), Some("https://store-images.s-microsoft.com/image/apps.1.poster?w=600&h=900&q=90"));
        let hero = source(&mut art, ArtworkKind::Hero).await?;
        assert_eq!(hero.as_deref(), Some("https://store-images.s-microsoft.com/image/apps.1.wide?w=1920&q=90"));
        assert_eq!(source(&mut art, ArtworkKind::Logo).await?, None, "the title is shown as text");
        assert_eq!((shops.asked("autosuggest"), shops.asked("bigIds")), (1, 1));
        Ok(())
    }

    #[tokio::test]
    async fn a_store_that_does_not_answer_is_no_no_and_is_not_asked_again() -> AppResult<()> {
        let found = FakeShops {
            answers: vec![("autosuggest", xbox(&[("9P", "Forza Horizon 5 Standard Edition")])), ("bigIds", xbox_images())],
            pictures: vec!["store-images"],
            down: vec!["steampowered"],
            ..FakeShops::default()
        };
        let mut art = StoreArt::new(&found, "Forza Horizon 5", None, Path::new(""));
        assert!(source(&mut art, ArtworkKind::Cover).await?.is_some(), "Xbox stands in");
        assert!(art.picture(ArtworkKind::Logo).await.is_err(), "only Steam could have had it");
        assert_eq!(found.asked("storesearch"), 1);

        let offline = FakeShops { down: vec!["steampowered", "microsoft"], ..FakeShops::default() };
        let mut art = StoreArt::new(&offline, "Hades", None, Path::new(""));
        for kind in [ArtworkKind::Cover, ArtworkKind::Hero, ArtworkKind::Logo] {
            assert!(art.picture(kind).await.is_err());
        }
        assert_eq!((offline.asked("storesearch"), offline.asked("autosuggest")), (1, 1));
        Ok(())
    }

    #[tokio::test]
    async fn an_edition_in_the_folder_name_is_also_looked_for_without_it() -> AppResult<()> {
        let shops = FakeShops {
            answers: vec![("(\"term\", \"Red Dead Redemption 2\")", steam(&[(4, "Red Dead Redemption 2")]))],
            pictures: vec!["/4/library_600x900"],
            ..FakeShops::default()
        };
        let mut art = StoreArt::new(&shops, "Red Dead Redemption 2 - Ultimate Edition", None, Path::new(""));
        assert!(source(&mut art, ArtworkKind::Cover).await?.is_some());
        assert_eq!(without_edition("The Witcher 3: Wild Hunt - Game of the Year Edition").as_deref(), Some("The Witcher 3: Wild Hunt"));
        assert_eq!(without_edition("Sekiro GOTY").as_deref(), Some("Sekiro"));
        assert_eq!(without_edition("Far Cry 5 Gold Edition").as_deref(), Some("Far Cry 5"));
        assert_eq!(without_edition("Tekken 7 - Digital Deluxe Edition").as_deref(), Some("Tekken 7"));
        for whole in ["Disco Elysium The Final Cut", "Anniversary", "Definitive Edition", ""] {
            assert_eq!(without_edition(whole), None, "{whole}");
        }
        Ok(())
    }

    /// `cargo test -- --ignored the_real_stores`: the addresses are not
    /// documented, so this tells whether they still work.
    #[tokio::test]
    #[ignore = "asks Steam and the Xbox store"]
    async fn the_real_stores_still_have_pictures() -> AppResult<()> {
        let web = ShopWeb::new()?;
        for (title, logo) in [("Crimson Desert", true), ("God of War Ragnarok", true), ("Red Dead Redemption 2 Ultimate Edition", true), ("Alan Wake 2", false)] {
            let mut art = StoreArt::new(&web, title, None, Path::new(""));
            for kind in [ArtworkKind::Cover, ArtworkKind::Hero, ArtworkKind::Logo] {
                let found = art.picture(kind).await?;
                assert_eq!(found.is_some(), logo || kind != ArtworkKind::Logo, "{title} {kind:?}");
                if let Some(bytes) = found {
                    let size = image::load_from_memory(&bytes)?;
                    tracing::info!(title, ?kind, width = size.width(), height = size.height());
                    assert!(if kind == ArtworkKind::Cover { size.width() < size.height() } else { size.width() > size.height() }, "{title} {kind:?}");
                }
            }
        }
        for (title, id) in [("Dead Space", 1693980), ("Prey", 480490), ("Call of Duty Modern Warfare 2", 10180), ("Hades", 1145360)] {
            assert_eq!(StoreArt::new(&web, title, None, Path::new("")).find_on_steam().await?, Some(id), "{title}");
        }
        assert!(StoreArt::new(&web, "No Such Game As This One 42", None, Path::new("")).picture(ArtworkKind::Cover).await?.is_none());
        Ok(())
    }

    #[test]
    fn a_numbered_sequel_is_no_edition_at_the_xbox_store() {
        let pick = |title: &str, name: &str| pick_named(title, std::iter::once(((), name)), xbox_appends).is_some();
        for (title, sequel) in [
            ("Mortal Kombat", "Mortal Kombat 11"),
            ("Mortal Kombat", "Mortal Kombat X"),
            ("Mega Man", "Mega Man 11"),
            ("WRC", "WRC 10 Deluxe Edition Xbox One & Xbox Series X|S"),
            ("Titan", "Titan One"),
            ("Minecraft", "Minecraft Dungeons"),
        ] {
            assert!(!pick(title, sequel), "{sequel}");
        }
        for (title, edition) in [
            ("Forza Horizon 5", "Forza Horizon 5 Standard Edition"),
            ("WRC 10", "WRC 10 Deluxe Edition Xbox One & Xbox Series X|S"),
            ("Mortal Kombat 11", "Mortal Kombat 11 Ultimate"),
            ("Minecraft", "Minecraft for Windows 10/11"),
            ("Minecraft", "Minecraft: Java & Bedrock Edition for PC"),
        ] {
            assert!(pick(title, edition), "{edition}");
        }
    }

    #[test]
    fn only_pictures_of_the_xbox_store_pass() -> AppResult<()> {
        assert_eq!(parse_xbox_pictures(xbox_images().as_bytes())?.cover.as_deref(), Some("//store-images.s-microsoft.com/image/apps.1.poster"));
        for bad in ["//evil.test/image/a", "//store-images.s-microsoft.com/image/", "//store-images.s-microsoft.com/image/a/../b", "//store-images.s-microsoft.com/image/a?u=x"] {
            assert!(!is_xbox_image(bad), "{bad}");
        }
        let odd = br#"{"Results":[{"Products":[{"ProductId":"9P&x=1","Title":"A","Type":"Game"},{"ProductId":"9A","Title":"B","Type":"Durable"}]}]}"#;
        assert!(parse_xbox_search(odd)?.is_empty());
        assert!(parse_xbox_search(b"<html>").is_err());
        Ok(())
    }
}
