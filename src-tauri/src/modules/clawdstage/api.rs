//! ClawdStage's control API: HTTP on this computer's own `127.0.0.1`, on a
//! port and with a token that are new at every start.
//!
//! A client of its own: `core::net` refuses everything but public `https`
//! addresses, and stays so. This one can reach nothing but
//! `http://127.0.0.1:<port>`: the address is put together here from a number,
//! no proxy is asked and no redirect followed. The token lives in [`Api`]
//! only, which has no `Debug`; errors are ours, never `reqwest`'s (whose text
//! holds the address).

use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::model::{ActivityType, Card, CardButton, CardChanges, CardSettings, ClawdstageError, Delivery, HookProblem, Live, Project, ProjectPage};
use super::process::Greeting;
use crate::core::error::AppResult;

const ANSWER_WITHIN: Duration = Duration::from_secs(4);
/// It asks Claude Code for its version first.
const HOOKS_WITHIN: Duration = Duration::from_secs(30);
const MAX_ANSWER: usize = 1024 * 1024;

type Answer<T> = Result<T, ClawdstageError>;

#[derive(Clone)]
pub struct Api {
    client: reqwest::Client,
    port: u16,
    token: String,
}

impl Api {
    pub fn new(greeting: &Greeting) -> AppResult<Self> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .http1_only()
            // ClawdStage ends while we live: a kept connection would be a dead one.
            .pool_max_idle_per_host(0)
            .connect_timeout(Duration::from_secs(2))
            .build()?;
        Ok(Self { client, port: greeting.api_port, token: greeting.api_token.clone() })
    }

    /// `assets`: the only folder pictures may come from.
    pub async fn live(&self, assets: &str) -> Answer<Live> {
        let state: State = self.ask(Method::GET, "state", None, ANSWER_WITHIN).await?;
        Ok(state.shown(assets))
    }

    pub async fn pause(&self, on: bool) -> Answer<()> {
        self.change(json!({ "paused": on })).await
    }

    pub async fn settings(&self, changes: &CardChanges) -> Answer<()> {
        self.change(json!({ "settings": changes })).await
    }

    pub async fn hide(&self, entry: &str, hidden: bool) -> Answer<()> {
        self.change(if hidden { json!({ "hide": entry }) } else { json!({ "unhide": entry }) }).await
    }

    /// Adds the hooks (only ever after the user's own yes) or takes them and the consent back.
    pub async fn hooks(&self, on: bool) -> Answer<()> {
        match self.ask::<Value>(Method::POST, "hooks", Some(json!({ "installed": on })), HOOKS_WITHIN).await {
            Err(ClawdstageError::Refused) => Err(ClawdstageError::HooksNotChanged),
            other => other.map(drop),
        }
    }

    async fn change(&self, what: Value) -> Answer<()> {
        self.ask::<Value>(Method::POST, "change", Some(what), ANSWER_WITHIN).await.map(drop)
    }

    async fn ask<T: DeserializeOwned>(&self, method: Method, what: &str, body: Option<Value>, within: Duration) -> Answer<T> {
        let url = format!("http://127.0.0.1:{}/api/{what}", self.port);
        let mut request = self.client.request(method, url).bearer_auth(&self.token).timeout(within);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let mut answer = request.send().await.map_err(|_| ClawdstageError::Unreachable)?;
        let status = answer.status();
        let mut bytes = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(|_| ClawdstageError::Unreachable)? {
            if bytes.len() + chunk.len() > MAX_ANSWER {
                return Err(ClawdstageError::Unreachable);
            }
            bytes.extend_from_slice(&chunk);
        }
        if status == StatusCode::OK {
            return serde_json::from_slice(&bytes).map_err(|_| ClawdstageError::Unreachable);
        }
        // The sentence beside the code can quote a project's name: not even logged.
        let code = serde_json::from_slice::<Refusal>(&bytes).ok().and_then(|refusal| refusal.code);
        tracing::warn!(status = status.as_u16(), code = code.as_deref().unwrap_or("none"), what, "ClawdStage refused a request");
        Err(match code.as_deref() {
            Some("nothingToHide") => ClawdstageError::NothingToHide,
            Some("badApplicationId") => ClawdstageError::BadApplicationId,
            Some("badButton") => ClawdstageError::BadButton,
            _ => ClawdstageError::Refused,
        })
    }
}

#[derive(Deserialize)]
struct Refusal {
    #[serde(default)]
    code: Option<String>,
}

/// `GET /api/state`; what the page does not show is left out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    settings: Settings,
    paused: bool,
    hooks_installed: bool,
    delivery: Delivery,
    live: Option<Activity>,
    projects: Vec<Project>,
    #[serde(default)]
    project_page: Option<ProjectPage>,
    #[serde(default)]
    problems: Vec<HookProblem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    #[serde(flatten)]
    card: CardSettings,
    #[serde(default)]
    stealth: Vec<String>,
    #[serde(default)]
    manage_hooks: bool,
}

/// In Discord's own field names.
#[derive(Deserialize)]
struct Activity {
    #[serde(rename = "type", default)]
    kind: u8,
    details: Option<String>,
    state: Option<String>,
    timestamps: Option<Timestamps>,
    assets: Option<Assets>,
    #[serde(default)]
    buttons: Vec<CardButton>,
}

#[derive(Deserialize)]
struct Timestamps {
    start: Option<u64>,
}

#[derive(Deserialize)]
struct Assets {
    large_image: Option<String>,
    large_text: Option<String>,
}

impl State {
    fn shown(self, assets: &str) -> Live {
        Live {
            card_settings: self.settings.card,
            hidden: self.settings.stealth,
            hooks_agreed: self.settings.manage_hooks,
            hooks_installed: self.hooks_installed,
            paused: self.paused,
            delivery: self.delivery,
            card: self.live.map(|live| live.shown(assets)),
            project_page: self.project_page,
            projects: self.projects,
            problems: self.problems,
        }
    }
}

impl Activity {
    fn shown(self, folder: &str) -> Card {
        let (image, image_text) = self.assets.map_or((None, None), |assets| (assets.large_image, assets.large_text));
        Card {
            activity_type: if self.kind == 3 { ActivityType::Watching } else { ActivityType::Playing },
            details: self.details,
            state: self.state,
            started_at: self.timestamps.and_then(|t| t.start),
            image: image.filter(|url| is_picture_of(url, folder)),
            image_text,
            buttons: self.buttons,
        }
    }
}

/// A plain file name right in `folder`: no way out of it, no question after it.
fn is_picture_of(url: &str, folder: &str) -> bool {
    url.strip_prefix(folder)
        .and_then(|name| name.strip_suffix(".gif").or_else(|| name.strip_suffix(".webp")))
        .is_some_and(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

#[cfg(test)]
pub mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, PoisonError};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    pub const STATE: &str = r#"{"version":"0.0.3","settings":{"showProject":true,"showFolder":false,"showFile":false,"showAgents":true,"showVerb":true,"showTimer":true,"activityType":"playing","reportSeconds":20,"stealth":["client"],"port":47650,"manageHooks":true},"paused":false,"autostart":null,"hooksInstalled":true,"delivery":"done","live":{"type":3,"status_display_type":2,"details":"Combing… ✻","state":"my-project","timestamps":{"start":1700000000000},"assets":{"large_image":"https://pictures/clawd-coding-hat.gif","large_text":"Editing code"}},"projects":[{"path":"C:\\Projects\\my-project","name":"my-project","hidden":false}],"problems":["allHooksOff","somethingNew"],"later":1}"#;

    /// What was asked, as `METHOD path body`, and what is answered next
    /// (`{}` with 200 once the list is empty, the state always).
    #[derive(Default)]
    pub struct Asked {
        pub lines: Mutex<Vec<String>>,
        pub heads: Mutex<Vec<String>>,
        pub answers: Mutex<VecDeque<(u16, String)>>,
        /// Holds the next answer with the state back, until it is told to go on.
        pub hold: Mutex<Option<Arc<tokio::sync::Notify>>>,
    }

    impl Asked {
        pub fn lines(&self) -> Vec<String> {
            self.lines.lock().unwrap_or_else(PoisonError::into_inner).clone()
        }
    }

    /// A server that answers as ClawdStage would; its port and its notes.
    pub async fn server() -> AppResult<(u16, Arc<Asked>)> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let (port, asked) = (listener.local_addr()?.port(), Arc::new(Asked::default()));
        let notes = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let notes = Arc::clone(&notes);
                tokio::spawn(async move {
                    let mut got = Vec::new();
                    let (head, body) = loop {
                        let mut part = [0_u8; 1024];
                        let Ok(read) = stream.read(&mut part).await else { return };
                        got.extend_from_slice(part.get(..read).unwrap_or_default());
                        let text = String::from_utf8_lossy(&got).into_owned();
                        let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                        let wanted = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|n| n.trim().parse::<usize>().ok()));
                        if read == 0 || body.len() >= wanted.unwrap_or(0) {
                            break (head.to_owned(), body.to_owned());
                        }
                    };
                    let first = head.lines().next().unwrap_or_default().trim_end_matches(" HTTP/1.1").to_owned();
                    let is_state = first == "GET /api/state";
                    if !is_state {
                        notes.lines.lock().unwrap_or_else(PoisonError::into_inner).push(format!("{first} {body}").trim().to_owned());
                    }
                    notes.heads.lock().unwrap_or_else(PoisonError::into_inner).push(head);
                    let next = notes.answers.lock().unwrap_or_else(PoisonError::into_inner).pop_front();
                    let hold = if is_state { notes.hold.lock().unwrap_or_else(PoisonError::into_inner).take() } else { None };
                    if let Some(hold) = hold {
                        hold.notified().await;
                    }
                    let (status, body) = next.unwrap_or_else(|| (200, if is_state { STATE.to_owned() } else { "{}".to_owned() }));
                    let answer = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nLocation: http://127.0.0.1:1/\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = stream.write_all(answer.as_bytes()).await;
                });
            }
        });
        Ok((port, asked))
    }

    fn api(port: u16) -> AppResult<Api> {
        Api::new(&Greeting { api_port: port, api_token: "SECRET".into(), version: "0.0.3".into() })
    }

    #[tokio::test]
    async fn it_shows_the_state_with_pictures_of_the_pinned_folder_only() -> AppResult<()> {
        let (port, asked) = server().await?;
        let live = api(port)?.live("https://pictures/").await?;
        let json = serde_json::to_value(&live).map_err(std::io::Error::from)?;
        assert_eq!(json["card"], json!({ "activityType": "watching", "details": "Combing… ✻", "state": "my-project", "startedAt": 1_700_000_000_000_u64, "image": "https://pictures/clawd-coding-hat.gif", "imageText": "Editing code", "buttons": [] }));
        assert_eq!((&json["hidden"], &json["hooksAgreed"], &json["delivery"]), (&json!(["client"]), &json!(true), &json!("done")));
        assert_eq!(json["problems"], json!(["allHooksOff", "unknown"]), "words of a newer version do no harm");
        assert_eq!(json["cardSettings"]["reportSeconds"], 20);
        assert_eq!(json["cardSettings"]["hideIdleMinutes"], 0, "left out of the answer while it is 0");
        let card = &json["cardSettings"];
        assert_eq!((&card["clawdstageButton"], &card["projectButton"], &card["customButton"]), (&json!(false), &json!(false), &json!(false)));
        assert_eq!((&card["customButtonLabel"], &card["customButtonUrl"], &json["projectPage"]), (&Value::Null, &Value::Null, &Value::Null));
        assert!(!json.to_string().contains("47650"), "no ports for the webview");
        assert_eq!(api(port)?.live("https://elsewhere/").await?.card.and_then(|c| c.image), None);
        let heads = asked.heads.lock().unwrap_or_else(PoisonError::into_inner).join("\n").to_ascii_lowercase();
        assert!(heads.contains(&format!("host: 127.0.0.1:{port}")) && heads.contains("authorization: bearer secret") && !heads.contains("origin:"), "{heads}");
        Ok(())
    }

    #[tokio::test]
    async fn it_shows_how_long_an_idle_card_stays() -> AppResult<()> {
        let (port, asked) = server().await?;
        let state = STATE.replace(r#""reportSeconds":20,"#, r#""reportSeconds":20,"hideIdleMinutes":30,"#);
        asked.answers.lock().unwrap_or_else(PoisonError::into_inner).push_back((200, state));
        assert_eq!(api(port)?.live("x").await?.card_settings.hide_idle_minutes, 30);
        Ok(())
    }

    #[tokio::test]
    async fn it_shows_the_buttons_and_what_is_known_of_the_projects_page() -> AppResult<()> {
        let (port, asked) = server().await?;
        let state = STATE
            .replace(r#""reportSeconds":20,"#, r#""reportSeconds":20,"projectButton":true,"customButton":true,"customButtonLabel":"My GitHub","customButtonUrl":"https://github.com/me","#)
            .replace(r#""assets":{"#, r#""buttons":[{"label":"my-project","url":"https://github.com/me/my-project"},{"label":"My GitHub","url":"https://github.com/me"}],"assets":{"#);
        for (said, page) in [("null", None), ("\"asking\"", Some(ProjectPage::Asking)), ("\"public\"", Some(ProjectPage::Public)), ("\"none\"", Some(ProjectPage::None)), ("\"unknown\"", Some(ProjectPage::Unknown)), ("\"somethingNew\"", Some(ProjectPage::Other))] {
            let state = state.replace(r#""later":1"#, &format!(r#""projectPage":{said}"#));
            asked.answers.lock().unwrap_or_else(PoisonError::into_inner).push_back((200, state));
            let live = api(port)?.live("x").await?;
            assert_eq!(live.project_page, page, "{said}");
            let json = serde_json::to_value(&live).map_err(std::io::Error::from)?;
            let card = &json["cardSettings"];
            assert_eq!((&card["clawdstageButton"], &card["projectButton"], &card["customButton"]), (&json!(false), &json!(true), &json!(true)));
            assert_eq!((&card["customButtonLabel"], &card["customButtonUrl"]), (&json!("My GitHub"), &json!("https://github.com/me")));
            assert_eq!(json["card"]["buttons"], json!([{ "label": "my-project", "url": "https://github.com/me/my-project" }, { "label": "My GitHub", "url": "https://github.com/me" }]));
        }
        Ok(())
    }

    #[tokio::test]
    async fn it_asks_as_the_contract_says() -> AppResult<()> {
        let (port, asked) = server().await?;
        let api = api(port)?;
        api.pause(true).await?;
        api.settings(&CardChanges { show_file: Some(true), ..CardChanges::default() }).await?;
        api.settings(&CardChanges { hide_idle_minutes: Some(0), ..CardChanges::default() }).await?;
        let button = |on: bool, label: &str, url: &str| CardChanges { custom_button: Some(on), custom_button_label: Some(label.into()), custom_button_url: Some(url.into()), ..CardChanges::default() };
        api.settings(&button(true, "My GitHub", "https://github.com/me")).await?;
        api.settings(&button(false, "", "")).await?;
        api.hide("client", true).await?;
        api.hide("client", false).await?;
        api.hooks(false).await?;
        let lines = [
            r#"{"paused":true}"#,
            r#"{"settings":{"showFile":true}}"#,
            r#"{"settings":{"hideIdleMinutes":0}}"#,
            r#"{"settings":{"customButton":true,"customButtonLabel":"My GitHub","customButtonUrl":"https://github.com/me"}}"#,
            r#"{"settings":{"customButton":false,"customButtonLabel":"","customButtonUrl":""}}"#,
            r#"{"hide":"client"}"#,
            r#"{"unhide":"client"}"#,
        ];
        let mut wanted: Vec<String> = lines.iter().map(|body| format!("POST /api/change {body}")).collect();
        wanted.push("POST /api/hooks {\"installed\":false}".into());
        assert_eq!(asked.lines(), wanted);
        Ok(())
    }

    #[tokio::test]
    async fn refusals_become_codes_and_never_quote_anything() -> AppResult<()> {
        let (port, asked) = server().await?;
        let api = api(port)?;
        let say = |status: u16, body: &str| asked.answers.lock().unwrap_or_else(PoisonError::into_inner).push_back((status, body.to_owned()));
        for (body, error) in [
            (r#"{"error":"secret-project*","code":"nothingToHide"}"#, ClawdstageError::NothingToHide),
            (r#"{"error":"x","code":"badApplicationId"}"#, ClawdstageError::BadApplicationId),
            (r#"{"error":"secret-project","code":"badButton"}"#, ClawdstageError::BadButton),
            (r#"{"error":"secret-project","code":null}"#, ClawdstageError::Refused),
            ("not json", ClawdstageError::Refused),
        ] {
            say(400, body);
            let got = api.hide("secret-project*", true).await;
            assert!(!format!("{got:?}").contains("secret-project"));
            assert_eq!(got, Err(error));
        }
        say(400, r#"{"error":"Claude Code is too old","code":null}"#);
        assert_eq!(api.hooks(true).await, Err(ClawdstageError::HooksNotChanged));
        // No redirect is followed, and half an answer is none.
        say(302, "");
        assert_eq!(api.pause(true).await, Err(ClawdstageError::Refused));
        say(200, "{");
        assert!(matches!(api.live("x").await, Err(ClawdstageError::Unreachable)));
        Ok(())
    }

    #[tokio::test]
    async fn nobody_there_is_told_without_the_address() -> AppResult<()> {
        let port = TcpListener::bind("127.0.0.1:0").await?.local_addr()?.port();
        let Err(err) = api(port)?.pause(true).await else { return Err(crate::core::error::AppError::Cancelled) };
        let said = format!("{err:?} {err}");
        assert!(!said.contains(&port.to_string()) && !said.contains("SECRET"), "{said}");
        Ok(())
    }

    #[test]
    fn a_picture_is_a_plain_file_of_that_folder() {
        assert!(is_picture_of("https://a/b/x-y_1.gif", "https://a/b/"));
        for no in ["https://a/b/../c.gif", "https://a/b/c/d.gif", "https://a/b/.gif", "https://a/b/c.gif?x", "https://a/b/c%2f.gif", "https://a/b/c.png", "https://other/c.gif"] {
            assert!(!is_picture_of(no, "https://a/b/"), "{no}");
        }
    }
}
